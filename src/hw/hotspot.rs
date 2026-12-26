//! Hotspot Wi-Fi đồng thời (wlo1 giữ kết nối, ap0 phát), port từ `wifi-hotspot`.
//! Các bước: ap0 (iw) -> NetworkManager bỏ qua ap0 -> hostapd -> dnsmasq (DHCP) -> NAT iptables -> UFW.
//! Lỗi ở bất kỳ bước nào thì dọn sạch (dừng tiến trình, xoá rule, xoá ap0).
use super::runner::{Runner, comm};
use crate::helper_proto::{Client, HotspotProfile, HotspotStatus};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::Ipv4Addr,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

// ---------- kiểm hợp lệ ----------

fn safe_name(s: &str) -> bool {
    // Không bắt đầu bằng '-' (tránh bị hiểu là tuỳ chọn của iw/ip/iptables), tối đa 15 ký tự như IFNAMSIZ.
    !s.is_empty()
        && s.len() <= 32
        && !s.starts_with(['-', '.'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subnet {
    base: u32,
    prefix: u8,
}
impl Subnet {
    pub fn parse(s: &str) -> Result<Self, String> {
        let bad = || "subnet must be a valid IPv4 network (e.g. 10.42.0.0/24)".to_string();
        let (ip, p) = s.split_once('/').ok_or_else(bad)?;
        let ip: Ipv4Addr = ip.parse().map_err(|_| bad())?;
        let prefix: u8 = p.parse().map_err(|_| bad())?;
        if prefix > 32 {
            return Err(bad());
        }
        if prefix > 30 {
            return Err("subnet needs at least two usable addresses".into());
        }
        let mask = u32::MAX << (32 - prefix);
        Ok(Self {
            base: u32::from(ip) & mask,
            prefix,
        })
    }
    fn size(self) -> u64 {
        1u64 << (32 - self.prefix)
    }
    pub fn usable(self) -> u64 {
        self.size() - 2
    }
    /// Địa chỉ dùng được thứ `n` (0 = địa chỉ đầu = gateway).
    pub fn host(self, n: u64) -> Ipv4Addr {
        Ipv4Addr::from(self.base + 1 + n as u32)
    }
    pub fn contains_host(self, ip: Ipv4Addr) -> bool {
        let v = u64::from(u32::from(ip));
        let (lo, hi) = (u64::from(self.base), u64::from(self.base) + self.size() - 1);
        v > lo && v < hi
    }
    pub fn netmask(self) -> Ipv4Addr {
        Ipv4Addr::from(u32::MAX << (32 - self.prefix))
    }
    pub fn network(self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.base), self.prefix)
    }
}

fn is_mac(s: &str) -> bool {
    let p: Vec<&str> = s.split(':').collect();
    p.len() == 6 && p.iter().all(|b| b.len() == 2 && b.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Kiểm hồ sơ; trả về bản chuẩn hoá (subnet về dạng mạng).
pub fn validate(name: &str, p: &HotspotProfile) -> Result<HotspotProfile, String> {
    if !safe_name(name) {
        return Err("profile name may only contain letters, digits, '.', '_' and '-'".into());
    }
    for (what, v) in [
        ("upstream_interface", &p.upstream_interface),
        ("ap_interface", &p.ap_interface),
    ] {
        if !safe_name(v) || v.len() > 15 {
            return Err(format!("{what} is invalid"));
        }
    }
    if !(1..=32).contains(&p.ssid.len()) {
        return Err("SSID must be 1-32 bytes".into());
    }
    if p.ssid.chars().any(char::is_control) {
        return Err("SSID must not contain control characters".into());
    }
    if !p.password.is_empty() {
        if !(8..=63).contains(&p.password.chars().count()) {
            return Err("WPA2 password must be 8-63 characters".into());
        }
        if p.password.chars().any(|c| !(' '..='~').contains(&c)) {
            return Err("password may only contain printable ASCII characters".into());
        }
    }
    let channel_ok = match p.band.as_str() {
        "2.4" => (1..=14).contains(&p.channel),
        "5" => (36..=196).contains(&p.channel),
        _ => return Err("band must be 2.4 or 5".into()),
    };
    if !channel_ok {
        return Err(format!("channel {} is invalid for the {} GHz band", p.channel, p.band));
    }
    let net = Subnet::parse(&p.subnet)?;
    for (mac, ip) in &p.static_leases {
        if !is_mac(mac) {
            return Err(format!("static_leases: MAC sai {mac:?}"));
        }
        let ip: Ipv4Addr = ip
            .parse()
            .map_err(|_| format!("static_leases: IPv4 sai {ip:?}"))?;
        if !net.contains_host(ip) {
            return Err(format!("static_leases: {ip} is outside {}", net.network()));
        }
    }
    let mut out = p.clone();
    out.subnet = net.network();
    Ok(out)
}

// ---------- sinh cấu hình / lệnh (hàm thuần, có test) ----------

pub fn gateway_address(p: &HotspotProfile) -> Result<String, String> {
    let n = Subnet::parse(&p.subnet)?;
    Ok(format!("{}/{}", n.host(0), n.prefix))
}

pub fn dhcp_range(p: &HotspotProfile) -> Result<(String, String, String), String> {
    let n = Subnet::parse(&p.subnet)?;
    let hosts = n.usable();
    if hosts < 12 {
        return Err("subnet needs at least 12 usable addresses".into());
    }
    let start = n.host(9.min(hosts - 2));
    let end = n.host(249.min(hosts - 1));
    Ok((start.to_string(), end.to_string(), n.netmask().to_string()))
}

pub fn hostapd_config(p: &HotspotProfile) -> String {
    let mut lines = vec![
        format!("interface={}", p.ap_interface),
        "driver=nl80211".to_string(),
        format!("ssid={}", p.ssid),
        format!("hw_mode={}", if p.band == "5" { "a" } else { "g" }),
        format!("channel={}", p.channel),
        "country_code=VN".into(),
        "ieee80211d=1".into(),
        "ieee80211n=1".into(),
        "wmm_enabled=1".into(),
        "auth_algs=1".into(),
    ];
    if !p.password.is_empty() {
        lines.extend([
            "wpa=2".to_string(),
            "wpa_key_mgmt=WPA-PSK".into(),
            "rsn_pairwise=CCMP".into(),
            format!("wpa_passphrase={}", p.password),
        ]);
    }
    lines.push(String::new());
    lines.join("\n")
}

fn tag(name: &str) -> String {
    format!("qkit-hotspot-{name}")
}

pub fn nat_commands(name: &str, p: &HotspotProfile, add: bool) -> Vec<Vec<String>> {
    let op = if add { "-A" } else { "-D" };
    let t = tag(name);
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    vec![
        s(&[
            "iptables", "-t", "nat", op, "POSTROUTING", "-s", &p.subnet, "-o",
            &p.upstream_interface, "-m", "comment", "--comment", &format!("{t}-nat"), "-j",
            "MASQUERADE",
        ]),
        s(&[
            "iptables", op, "FORWARD", "-i", &p.ap_interface, "-o", &p.upstream_interface, "-m",
            "comment", "--comment", &format!("{t}-forward-out"), "-j", "ACCEPT",
        ]),
        s(&[
            "iptables", op, "FORWARD", "-i", &p.upstream_interface, "-o", &p.ap_interface, "-m",
            "conntrack", "--ctstate", "RELATED,ESTABLISHED", "-m", "comment", "--comment",
            &format!("{t}-forward-in"), "-j", "ACCEPT",
        ]),
    ]
}

/// Rule UFW: (lệnh, comment). Comment dùng để tìm lại khi dọn.
pub fn ufw_rules(name: &str, p: &HotspotProfile) -> Vec<(Vec<String>, String)> {
    let t = tag(name);
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let (ap, sub) = (p.ap_interface.as_str(), p.subnet.as_str());
    let mut rules = vec![];
    let dhcp = format!("{t}-dhcp");
    rules.push((
        s(&["ufw", "allow", "in", "on", ap, "to", "any", "port", "67", "proto", "udp", "comment", &dhcp]),
        dhcp,
    ));
    if p.allow_sunshine {
        for (ports, proto, suffix) in [
            ("47984,47989,47990,48010", "tcp", "sunshine-tcp"),
            ("47998,47999,48000,48002,48010", "udp", "sunshine-udp"),
            ("5353", "udp", "mdns"),
        ] {
            let c = format!("{t}-{suffix}");
            rules.push((
                s(&["ufw", "allow", "in", "on", ap, "from", sub, "to", "any", "port", ports, "proto", proto, "comment", &c]),
                c,
            ));
        }
    }
    if p.allow_tailscale {
        let c = format!("{t}-tailscale");
        rules.push((
            s(&["ufw", "allow", "in", "on", ap, "from", sub, "to", "any", "port", "41641", "proto", "udp", "comment", &c]),
            c,
        ));
    }
    let c = format!("{t}-forward");
    rules.push((
        s(&["ufw", "route", "allow", "in", "on", ap, "out", "on", &p.upstream_interface, "from", sub, "to", "any", "comment", &c]),
        c,
    ));
    rules
}

/// Số thứ tự các rule UFW mang comment bắt đầu bằng `prefix` (trong `ufw status numbered`), lớn trước.
pub fn ufw_numbers(status: &str, prefix: &str) -> Vec<u32> {
    let mut v: Vec<u32> = status
        .lines()
        .filter(|l| l.contains(&format!("# {prefix}")))
        .filter_map(|l| {
            let inner = l.trim_start().strip_prefix('[')?;
            inner.split(']').next()?.trim().parse().ok()
        })
        .collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    v
}

pub fn interface_names(iw_dev: &str) -> Vec<String> {
    iw_dev
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Interface "))
        .map(|n| n.trim().to_string())
        .collect()
}

/// (kênh, băng "2.4"/"5") từ `iw dev <if> info`.
pub fn parse_channel(info: &str) -> Option<(u32, &'static str)> {
    let l = info.lines().find(|l| l.contains("channel "))?;
    let rest = l.split("channel ").nth(1)?;
    let ch: u32 = rest.split_whitespace().next()?.parse().ok()?;
    let mhz: u32 = rest.split('(').nth(1)?.split_whitespace().next()?.parse().ok()?;
    Some((ch, if mhz < 3000 { "2.4" } else { "5" }))
}

pub fn concurrent_ok(iw_list: &str) -> bool {
    let lower = iw_list.to_lowercase();
    lower
        .find("valid interface combinations:")
        .is_some_and(|i| lower[i..].contains("managed") && lower[i..].contains("ap"))
}

pub fn format_duration(secs: u64) -> String {
    let (h, rest) = (secs / 3600, secs % 3600);
    if h > 0 {
        format!("{h}h{:02}m", rest / 60)
    } else {
        format!("{}m{:02}s", rest / 60, rest % 60)
    }
}

/// Thiết bị đang kết nối: `iw station dump` + file lease dnsmasq ("hạn mac ip tên id").
pub fn parse_clients(dump: &str, leases: &str) -> Vec<Client> {
    let mut by_mac = std::collections::HashMap::new();
    for l in leases.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 4 {
            by_mac.insert(f[1].to_lowercase(), (f[2].to_string(), f[3].to_string()));
        }
    }
    let mut out: Vec<Client> = vec![];
    for line in dump.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Station ") {
            let mac = rest.split_whitespace().next().unwrap_or("").to_lowercase();
            let (ip, host) = by_mac
                .get(&mac)
                .cloned()
                .unwrap_or(("?".into(), "?".into()));
            out.push(Client {
                mac,
                ip,
                host: if host == "*" { "?".into() } else { host },
                ..Client::default()
            });
        } else if let Some(c) = out.last_mut() {
            if let Some(v) = t.strip_prefix("signal:") {
                c.signal = format!("{} dBm", v.split_whitespace().next().unwrap_or("?"));
            } else if let Some(v) = t.strip_prefix("connected time:")
                && let Some(Ok(s)) = v.split_whitespace().next().map(str::parse::<u64>)
            {
                c.time = format_duration(s);
            }
        }
    }
    out
}

// ---------- trạng thái chạy ----------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Active {
    pub name: String,
    pub profile: HotspotProfile,
    pub created_interface: bool,
    pub hostapd_pid: Option<u32>,
    pub dnsmasq_pid: Option<u32>,
    pub nat_added: bool,
}

/// Thư mục chạy: `<run_dir>/hotspot` (0700) chứa state + cấu hình hostapd (có mật khẩu) + lease.
pub struct Dirs {
    pub dir: PathBuf,
}
impl Dirs {
    pub fn new(run_dir: &Path) -> Self {
        Self {
            dir: run_dir.join("hotspot"),
        }
    }
    fn state(&self) -> PathBuf {
        self.dir.join("state.json")
    }
    fn hostapd_conf(&self) -> PathBuf {
        self.dir.join("hostapd.conf")
    }
    fn hostapd_pid(&self) -> PathBuf {
        self.dir.join("hostapd.pid")
    }
    fn dnsmasq_pid(&self) -> PathBuf {
        self.dir.join("dnsmasq.pid")
    }
    fn leases(&self) -> PathBuf {
        self.dir.join("dnsmasq.leases")
    }
    fn log(&self) -> PathBuf {
        self.dir.join("hostapd.log")
    }
    pub fn load(&self) -> Option<Active> {
        serde_json::from_slice(&fs::read(self.state()).ok()?).ok()
    }
    fn save(&self, a: &Active) -> Result<(), String> {
        write_private(&self.state(), &serde_json::to_string(a).map_err(|e| e.to_string())?)
    }
    fn ensure(&self) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| format!("cannot create {}: {e}", self.dir.display()))?;
        fs::set_permissions(&self.dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .map_err(|e| e.to_string())
    }
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

fn read_pid(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn wait_for_pid(path: &Path, what: &str) -> Result<u32, String> {
    for _ in 0..30 {
        if let Some(p) = read_pid(path) {
            return Ok(p);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{what} ran but did not create a PID file"))
}

pub fn alive(pid: Option<u32>, name: &str) -> bool {
    pid.is_some_and(|p| comm(p).as_deref() == Some(name))
}

const CANNED_IW_LIST: &str = "valid interface combinations:\n * #{ managed } <= 1, #{ AP } <= 1\n";

fn ensure_capability(r: &Runner, p: &HotspotProfile) -> Result<(), String> {
    let st = r.query(
        &["nmcli", "-t", "-f", "GENERAL.STATE", "device", "show", &p.upstream_interface],
        "GENERAL.STATE:100 (connected)\n",
    )?;
    if !st.to_lowercase().contains("connected") && !st.contains(":100") {
        return Err(format!(
            "source Wi-Fi {} is not connected; connect to Wi-Fi first",
            p.upstream_interface
        ));
    }
    if !concurrent_ok(&r.query(&["iw", "list"], CANNED_IW_LIST)?) {
        return Err("the Wi-Fi driver cannot connect and broadcast at once (managed + AP)".into());
    }
    Ok(())
}

/// Một radio chỉ phát AP cùng kênh với Wi-Fi nguồn: nếu cùng băng thì theo kênh của nguồn.
fn follow_upstream(r: &mut Runner, p: &mut HotspotProfile) {
    if r.dry_run {
        return;
    }
    let info = r
        .query(&["iw", "dev", &p.upstream_interface, "info"], "")
        .unwrap_or_default();
    if let Some((ch, band)) = parse_channel(&info) {
        if band == p.band && ch != p.channel {
            r.warn(format!("source Wi-Fi is on channel {ch}; using it instead of {}", p.channel));
            p.channel = ch;
        } else if band != p.band {
            r.warn(format!("source Wi-Fi is on {band} GHz; broadcasting on {} GHz may fail", p.band));
        }
    }
}

fn apply_nat(r: &mut Runner, name: &str, p: &HotspotProfile) -> Result<bool, String> {
    let saved = r.query(&["iptables-save"], "")?;
    if saved.contains(&format!("{}-nat", tag(name))) {
        return Ok(false);
    }
    r.run(&["sysctl", "-w", "net.ipv4.ip_forward=1"], true)?;
    for c in nat_commands(name, p, true) {
        let a: Vec<&str> = c.iter().map(String::as_str).collect();
        r.run(&a, true)?;
    }
    Ok(true)
}

fn apply_firewall(r: &mut Runner, name: &str, p: &HotspotProfile) -> Result<(), String> {
    if !r.which("ufw") && !r.dry_run {
        return Ok(());
    }
    let status = r.query(&["ufw", "status"], "Status: active\n")?;
    if status.contains("Status: inactive") {
        r.warn("UFW is off: no firewall rule added");
        return Ok(());
    }
    for (cmd, comment) in ufw_rules(name, p) {
        if !status.contains(&comment) {
            let a: Vec<&str> = cmd.iter().map(String::as_str).collect();
            r.run(&a, true)?;
        }
    }
    Ok(())
}

fn remove_firewall(r: &mut Runner, name: &str) {
    if !r.which("ufw") {
        return;
    }
    let status = r
        .query(&["ufw", "status", "numbered"], "")
        .unwrap_or_default();
    if status.contains("Status: inactive") {
        return;
    }
    // Xoá từ số lớn xuống nhỏ để số thứ tự còn lại không đổi.
    for n in ufw_numbers(&status, &tag(name)) {
        let _ = r.run(&["ufw", "--force", "delete", &n.to_string()], false);
    }
}

fn cleanup(r: &mut Runner, a: &Active) {
    r.stop_pid(a.dnsmasq_pid, "dnsmasq");
    r.stop_pid(a.hostapd_pid, "hostapd");
    if a.nat_added {
        for c in nat_commands(&a.name, &a.profile, false) {
            let args: Vec<&str> = c.iter().map(String::as_str).collect();
            let _ = r.run(&args, false);
        }
    }
    remove_firewall(r, &a.name);
    if a.created_interface {
        let _ = r.run(&["iw", "dev", &a.profile.ap_interface, "del"], false);
    }
}

pub fn activate(
    r: &mut Runner,
    dirs: &Dirs,
    name: &str,
    profile: &HotspotProfile,
) -> Result<String, String> {
    let mut p = validate(name, profile)?;
    if let Some(cur) = dirs.load() {
        if alive(cur.hostapd_pid, "hostapd") && !r.dry_run {
            if cur.name == name {
                apply_firewall(r, name, &p)?;
                return Ok(format!("Hotspot '{name}' is already on."));
            }
            return Err(format!("profile '{}' is on; turn it off first", cur.name));
        }
        // State cũ (sau crash/boot): dọn trước khi bật lại.
        cleanup(r, &cur);
        let _ = fs::remove_file(dirs.state());
    }
    for tool in ["iw", "nmcli", "ip", "hostapd", "dnsmasq", "iptables", "iptables-save", "sysctl"] {
        if !r.which(tool) && !r.dry_run {
            return Err(format!("command {tool} is missing (install the matching package)"));
        }
    }
    ensure_capability(r, &p)?;
    follow_upstream(r, &mut p);
    let ap = p.ap_interface.clone();
    let existing = interface_names(&r.query(&["iw", "dev"], "phy#0\n\tInterface wlo1\n")?);
    let mut active = Active {
        name: name.to_string(),
        profile: p.clone(),
        created_interface: !existing.contains(&ap),
        hostapd_pid: None,
        dnsmasq_pid: None,
        nat_added: false,
    };
    if !r.dry_run {
        dirs.ensure()?;
        for f in [dirs.hostapd_pid(), dirs.dnsmasq_pid()] {
            let _ = fs::remove_file(f);
        }
    }
    let result = bring_up(r, dirs, name, &p, &mut active);
    match result {
        Ok(()) => {
            if !r.dry_run {
                dirs.save(&active)?;
            }
            Ok(format!(
                "Hotspot '{}' is broadcasting on {} ({ap}).",
                p.ssid,
                gateway_address(&p)?
            ))
        }
        Err(e) => {
            cleanup(r, &active);
            let _ = fs::remove_file(dirs.state());
            Err(e)
        }
    }
}

fn bring_up(
    r: &mut Runner,
    dirs: &Dirs,
    name: &str,
    p: &HotspotProfile,
    a: &mut Active,
) -> Result<(), String> {
    let (ap, up) = (p.ap_interface.as_str(), p.upstream_interface.as_str());
    if a.created_interface {
        r.run(&["iw", "dev", up, "interface", "add", ap, "type", "__ap"], true)?;
    }
    r.run(&["nmcli", "device", "set", ap, "managed", "no"], true)?;
    r.run(&["ip", "link", "set", ap, "down"], true)?;
    r.run(&["ip", "address", "flush", "dev", ap], true)?;
    r.run(&["ip", "address", "add", &gateway_address(p)?, "dev", ap], true)?;
    if !r.dry_run {
        write_private(&dirs.hostapd_conf(), &hostapd_config(p))?;
    }
    let (conf, pid, log) = (
        dirs.hostapd_conf().to_string_lossy().into_owned(),
        dirs.hostapd_pid().to_string_lossy().into_owned(),
        dirs.log().to_string_lossy().into_owned(),
    );
    r.daemon(&["hostapd", "-B", "-P", &pid, "-f", &log, &conf]).map_err(|e| {
        let tail = fs::read_to_string(dirs.log()).unwrap_or_default();
        let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        format!("hostapd cannot run: {e} {last}")
    })?;
    if !r.dry_run {
        a.hostapd_pid = Some(wait_for_pid(&dirs.hostapd_pid(), "hostapd")?);
    }
    let (start, end, mask) = dhcp_range(p)?;
    let gw = gateway_address(p)?.split('/').next().unwrap_or_default().to_string();
    let args: Vec<String> = [
        "dnsmasq".to_string(),
        "--conf-file=/dev/null".into(),
        "--port=0".into(),
        format!("--interface={ap}"),
        "--bind-dynamic".into(),
        format!("--dhcp-range={start},{end},{mask},12h"),
        format!("--dhcp-option=3,{gw}"),
        "--dhcp-option=6,1.1.1.1,8.8.8.8".into(),
        format!("--pid-file={}", dirs.dnsmasq_pid().display()),
        format!("--dhcp-leasefile={}", dirs.leases().display()),
    ]
    .into_iter()
    .chain(p.static_leases.iter().map(|(m, i)| format!("--dhcp-host={m},{i}")))
    .collect();
    let a_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    r.daemon(&a_refs)?;
    if !r.dry_run {
        a.dnsmasq_pid = Some(wait_for_pid(&dirs.dnsmasq_pid(), "dnsmasq")?);
    }
    a.nat_added = apply_nat(r, name, p)?;
    let addr = r.query(
        &["ip", "-4", "-o", "address", "show", "dev", ap],
        "2: ap0 inet 10.42.0.1/24 scope global ap0\n",
    )?;
    if addr.trim().is_empty() {
        return Err(format!("{ap} has no IPv4 address after starting"));
    }
    apply_firewall(r, name, p)
}

pub fn deactivate(r: &mut Runner, dirs: &Dirs) -> String {
    match dirs.load() {
        None => "Hotspot turned off.".into(),
        Some(a) => {
            cleanup(r, &a);
            if !r.dry_run {
                let _ = fs::remove_file(dirs.state());
                let _ = fs::remove_file(dirs.hostapd_conf());
            }
            "Hotspot turned off.".into()
        }
    }
}

pub fn station_dump(r: &Runner, ap: &str) -> String {
    r.query(&["iw", "dev", ap, "station", "dump"], "").unwrap_or_default()
}

pub fn status(r: &Runner, dirs: &Dirs) -> HotspotStatus {
    let Some(a) = dirs.load() else {
        return HotspotStatus::default();
    };
    if !alive(a.hostapd_pid, "hostapd") && !r.dry_run {
        return HotspotStatus::default();
    }
    let ap = &a.profile.ap_interface;
    let address = gateway_address(&a.profile).unwrap_or_default();
    let leases = fs::read_to_string(dirs.leases()).unwrap_or_default();
    HotspotStatus {
        active: true,
        profile: a.name.clone(),
        ssid: a.profile.ssid.clone(),
        address,
        clients: parse_clients(&station_dump(r, ap), &leases),
    }
}

/// Dọn khi helper dừng/khởi động lại: tắt hotspot còn sót.
pub fn cleanup_all(r: &mut Runner, dirs: &Dirs) -> String {
    deactivate(r, dirs)
}

/// Gọi mỗi ~30s: tắt hotspot nếu không có thiết bị quá `idle_minutes`. Trả về true nếu đã tắt.
pub fn idle_tick(r: &mut Runner, dirs: &Dirs, idle_since: &mut std::time::Instant) -> bool {
    let Some(a) = dirs.load() else {
        *idle_since = std::time::Instant::now();
        return false;
    };
    if !alive(a.hostapd_pid, "hostapd") {
        deactivate(r, dirs);
        return true;
    }
    if !station_dump(r, &a.profile.ap_interface).contains("Station ") {
        let limit = Duration::from_secs(u64::from(a.profile.idle_minutes) * 60);
        if a.profile.idle_minutes > 0 && idle_since.elapsed() >= limit {
            deactivate(r, dirs);
            return true;
        }
    } else {
        *idle_since = std::time::Instant::now();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> HotspotProfile {
        serde_json::from_str(
            r#"{"ssid":"QKit-Test","password":"secretpass","band":"2.4","channel":6,
                "static_leases":{"02:00:00:00:00:01":"10.42.0.200"}}"#,
        )
        .unwrap()
    }

    #[test]
    fn validates_like_the_python_original() {
        assert!(validate("home", &profile()).is_ok());
        let mut p = profile();
        p.password = "short".into();
        assert!(validate("home", &p).unwrap_err().contains("8-63"));
        p.password.clear();
        assert!(validate("home", &p).is_ok(), "mạng mở không mật khẩu");
        let mut p = profile();
        p.ssid = "x".repeat(33);
        assert!(validate("home", &p).is_err());
        let mut p = profile();
        p.band = "6".into();
        assert!(validate("home", &p).is_err());
        let mut p = profile();
        p.channel = 149;
        assert!(validate("home", &p).is_err(), "kênh 149 không thuộc 2.4GHz");
        let mut p = profile();
        p.subnet = "10.42.0.0/31".into();
        assert!(validate("home", &p).is_err());
        let mut p = profile();
        p.static_leases.insert("zz".into(), "10.42.0.9".into());
        assert!(validate("home", &p).is_err());
        let mut p = profile();
        p.static_leases.insert("aa:bb:cc:dd:ee:ff".into(), "10.43.0.9".into());
        assert!(validate("home", &p).unwrap_err().contains("outside"));
        assert!(validate("../x", &profile()).is_err());
        let mut p = profile();
        p.upstream_interface = "-h".into();
        assert!(validate("home", &p).is_err(), "tên giao diện không được giống tuỳ chọn");
        p.upstream_interface = "x".repeat(16);
        assert!(validate("home", &p).is_err());
        let mut p = profile();
        p.ssid = "a\0b".into();
        assert!(validate("home", &p).is_err());
        let mut p = profile();
        p.subnet = "10.42.0.77/24".into();
        assert_eq!(validate("home", &p).unwrap().subnet, "10.42.0.0/24");
    }
    #[test]
    fn addressing_matches_original() {
        let p = profile();
        assert_eq!(gateway_address(&p).unwrap(), "10.42.0.1/24");
        let (s, e, m) = dhcp_range(&p).unwrap();
        assert_eq!((s.as_str(), e.as_str(), m.as_str()), ("10.42.0.10", "10.42.0.250", "255.255.255.0"));
        let mut small = p.clone();
        small.subnet = "10.0.0.0/29".into();
        assert!(dhcp_range(&small).is_err());
    }
    #[test]
    fn hostapd_config_open_and_wpa() {
        let mut p = profile();
        let c = hostapd_config(&p);
        assert!(c.contains("hw_mode=g") && c.contains("channel=6") && c.contains("wpa_passphrase=secretpass"));
        p.password.clear();
        p.band = "5".into();
        let c = hostapd_config(&p);
        assert!(c.contains("hw_mode=a") && !c.contains("wpa"));
    }
    #[test]
    fn nat_and_ufw_rules_are_symmetric() {
        let p = profile();
        let add = nat_commands("home", &p, true);
        let del = nat_commands("home", &p, false);
        assert_eq!(add.len(), 3);
        for (a, d) in add.iter().zip(&del) {
            assert_eq!(a.len(), d.len());
            assert!(a.contains(&"-A".to_string()));
            assert!(d.contains(&"-D".to_string()));
        }
        assert!(add[0].join(" ").contains("MASQUERADE"));
        let rules = ufw_rules("home", &p);
        assert!(rules.iter().all(|(c, k)| c.last() == Some(k) && k.starts_with("qkit-hotspot-home-")));
        assert!(rules.len() >= 6);
        let mut q = p.clone();
        q.allow_sunshine = false;
        q.allow_tailscale = false;
        assert_eq!(ufw_rules("home", &q).len(), 2);
    }
    #[test]
    fn ufw_numbers_sorted_descending_and_scoped() {
        let status = "Status: active\n\n     To                         Action      From\n     --                         ------      ----\n[ 1] 22/tcp                     ALLOW IN    Anywhere\n[ 2] 67/udp on ap0              ALLOW IN    Anywhere                   # qkit-hotspot-home-dhcp\n[ 3] Anywhere on ap0            ALLOW FWD   10.42.0.0/24               # qkit-hotspot-home-forward\n[10] 80/tcp                     ALLOW IN    Anywhere                   # qkit-hotspot-other-x\n";
        assert_eq!(ufw_numbers(status, "qkit-hotspot-home"), vec![3, 2]);
        assert!(ufw_numbers(status, "qkit-hotspot-none").is_empty());
    }
    #[test]
    fn parses_iw_and_leases() {
        assert_eq!(interface_names("phy#0\n\tInterface wlo1\n\tInterface ap0\n"), vec!["wlo1", "ap0"]);
        assert_eq!(
            parse_channel("Interface wlo1\n\tchannel 36 (5180 MHz), width: 80 MHz"),
            Some((36, "5"))
        );
        assert_eq!(parse_channel("\tchannel 6 (2437 MHz), width: 20 MHz"), Some((6, "2.4")));
        assert!(concurrent_ok("valid interface combinations:\n * #{ managed } <= 1, #{ AP } <= 1\n"));
        assert!(!concurrent_ok("valid interface combinations:\n * #{ managed } <= 2\n"));
        let dump = "Station 02:00:00:00:00:01 (on ap0)\n\tconnected time:\t3725 seconds\n\tsignal:  \t-52 dBm\nStation 11:22:33:44:55:66 (on ap0)\n\tsignal: -70 [-70] dBm\n";
        let leases = "1700000000 02:00:00:00:00:01 10.42.0.200 phone 01:ac\n";
        let c = parse_clients(dump, leases);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].ip.as_str(), c[0].host.as_str(), c[0].time.as_str()), ("10.42.0.200", "phone", "1h02m"));
        assert_eq!(c[0].signal, "-52 dBm");
        assert_eq!((c[1].ip.as_str(), c[1].signal.as_str()), ("?", "-70 dBm"));
    }
    #[test]
    fn dry_run_activate_lists_every_step_in_order() {
        let d = tempfile::tempdir().unwrap();
        let dirs = Dirs::new(d.path());
        let mut r = Runner::new(true);
        let msg = activate(&mut r, &dirs, "home", &profile()).unwrap();
        assert!(msg.contains("QKit-Test"));
        let log = r.log.join("\n");
        let order = [
            "iw dev wlo1 interface add ap0 type __ap",
            "nmcli device set ap0 managed no",
            "ip address add 10.42.0.1/24 dev ap0",
            "hostapd -B",
            "dnsmasq --conf-file=/dev/null",
            "--dhcp-host=02:00:00:00:00:01,10.42.0.200",
            "sysctl -w net.ipv4.ip_forward=1",
            "MASQUERADE",
            "ufw allow in on ap0",
        ];
        let mut at = 0;
        for step in order {
            let i = log[at..].find(step).unwrap_or_else(|| panic!("thiếu bước {step}\n{log}"));
            at += i;
        }
        assert!(!dirs.state().exists(), "dry-run không ghi state");
    }
    #[test]
    fn failure_cleans_up_what_it_created() {
        // Mật khẩu hợp lệ nhưng thiếu kênh: lỗi sớm không đụng máy.
        let d = tempfile::tempdir().unwrap();
        let dirs = Dirs::new(d.path());
        let mut r = Runner::new(true);
        let mut p = profile();
        p.ssid.clear();
        assert!(activate(&mut r, &dirs, "home", &p).is_err());
        assert!(r.log.is_empty(), "lỗi hợp lệ không được chạy lệnh nào");
        // Có state cũ + hostapd đã chết: dọn rồi bật lại.
        let a = Active {
            name: "home".into(),
            profile: profile(),
            created_interface: true,
            hostapd_pid: Some(999_999),
            dnsmasq_pid: None,
            nat_added: true,
        };
        dirs.ensure().unwrap();
        dirs.save(&a).unwrap();
        let mut r = Runner::new(true);
        let msg = deactivate(&mut r, &dirs);
        assert!(msg.contains("off"));
        let log = r.log.join("\n");
        assert!(log.contains("iptables -t nat -D POSTROUTING"), "{log}");
        assert!(log.contains("iw dev ap0 del"));
    }
}
