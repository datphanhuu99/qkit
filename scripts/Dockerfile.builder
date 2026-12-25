FROM builder-linux:22.04
RUN apt-get update && apt-get install -y --no-install-recommends libgtk-4-dev && rm -rf /var/lib/apt/lists/*
