.PHONY: build install clean ensure-cargo-deb install-helper uninstall-helper

CARGO_DEB_VERSION := 3.8.0

SUDO ?= $(shell if [ "$$(id -u)" -ne 0 ]; then printf sudo; fi)

build install: ensure-cargo-deb
	@mkdir -p output
	@set -eu; \
	staging=$$(mktemp -d "$(CURDIR)/output/.deb.XXXXXX"); \
	trap 'rm -rf -- "$$staging"' 0; \
	package=$$(cargo deb --locked --output "$$staging/" -- -j 2); \
	destination="$(CURDIR)/output/$${package##*/}"; \
	mv -f -- "$$package" "$$destination"; \
	printf 'Built %s\n' "$$destination"; \
	if [ "$@" = install ]; then \
		$(SUDO) apt-get install --reinstall "$$destination"; \
	fi

clean:
	cargo clean
	rm -rf -- output
	find scripts tests -type d -name __pycache__ -prune -exec rm -rf -- {} +
	find scripts tests -type f -name '*.pyc' -delete

ensure-cargo-deb:
	@if ! cargo deb --version >/dev/null 2>&1; then \
		printf 'Installing cargo-deb %s...\n' '$(CARGO_DEB_VERSION)'; \
		cargo install cargo-deb --locked --version '=$(CARGO_DEB_VERSION)'; \
	fi

# Helper root: build bằng scripts/dbuild.sh trước; cài hoặc gỡ một lần bằng sudo.
install-helper:
	$(SUDO) python3 scripts/install-helper.py install --uid $$(id -u)

uninstall-helper:
	$(SUDO) python3 scripts/install-helper.py uninstall
