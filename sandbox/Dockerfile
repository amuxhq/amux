# The machine every sandbox starts as: on Fly Sprites, on E2B and on a
# person's own server. An ordinary Ubuntu server with Docker and the common
# languages. amux and the agents aren't in it, because they change most days
# and this doesn't.
#
# Built and checked by sandbox/build.sh.

FROM ubuntu:24.04 AS machine

ENV DEBIAN_FRONTEND=noninteractive
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]

# A package that is installed must not start its service here.
RUN printf '#!/bin/sh\nexit 101\n' > /usr/sbin/policy-rc.d && chmod +x /usr/sbin/policy-rc.d

# The system, and what almost every repository's setup reaches for. The
# kernel is for a person's own server, which boots this image as a machine;
# Sprites and E2B have their own.
RUN apt-get update -q \
 && apt-get install -yq --no-install-recommends \
      systemd systemd-sysv systemd-resolved systemd-timesyncd dbus udev kmod \
      linux-image-virtual \
      iproute2 iptables iputils-ping dnsutils netcat-openbsd socat openssh-client \
      ca-certificates curl wget gnupg sudo locales tzdata less man-db nano vim-tiny \
      procps psmisc lsof strace htop tmux file tree rsync zip unzip xz-utils zstd bzip2 \
      git git-lfs gh jq ripgrep fd-find sqlite3 shellcheck \
      build-essential clang lld cmake ninja-build pkg-config autoconf automake libtool gdb \
      libssl-dev zlib1g-dev libffi-dev libsqlite3-dev libreadline-dev libyaml-dev \
      libpq-dev default-libmysqlclient-dev libxml2-dev libxslt1-dev libbz2-dev liblzma-dev \
      python3 python3-dev python3-pip python3-venv pipx \
      ruby-full bundler \
      php-cli php-curl php-mbstring php-xml php-zip php-sqlite3 php-pgsql php-mysql php-intl composer \
      openjdk-21-jdk-headless maven \
      docker.io docker-compose-v2 docker-buildx \
      postgresql postgresql-contrib mysql-server redis-server \
 && locale-gen en_US.UTF-8 \
 && ln -s /usr/bin/fdfind /usr/local/bin/fd \
 && rm -rf /var/lib/apt/lists/* /var/cache/apt/archives/* /var/log/*.log /var/log/apt

# Ubuntu's Node, Go and Rust are too old for most repositories.
ARG NODE=26.15.1 NODE_SHA=382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae
ARG GO=1.27.5 GO_SHA=174b28eaedab04ef98bf14ee72d24122d14f66fcde618c76028b61d9f88fff91
ARG UV=0.14.0 UV_SHA=5ef099434875a9c9178db4c6d058b829f9b0619aaf9258ee38dec848acc216b9
ARG RUSTUP=1.29.4 RUSTUP_SHA=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
RUN fetch() { curl -fsSL --retry 3 "$1" -o /tmp/got && echo "$2  /tmp/got" | sha256sum -c --quiet; } \
 && fetch https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz $NODE_SHA \
 && tar -xJf /tmp/got -C /usr/local --strip-components=1 --no-same-owner --exclude='*/CHANGELOG.md' --exclude='*/README.md' --exclude='*/LICENSE' \
 && fetch https://go.dev/dl/go$GO.linux-amd64.tar.gz $GO_SHA \
 && tar -xzf /tmp/got -C /usr/local --no-same-owner && ln -s /usr/local/go/bin/go /usr/local/go/bin/gofmt /usr/local/bin/ \
 && fetch https://github.com/astral-sh/uv/releases/download/$UV/uv-x86_64-unknown-linux-gnu.tar.gz $UV_SHA \
 && tar -xzf /tmp/got -C /usr/local/bin --strip-components=1 --no-same-owner \
 && fetch https://static.rust-lang.org/rustup/archive/$RUSTUP/x86_64-unknown-linux-gnu/rustup-init $RUSTUP_SHA \
 && chmod +x /tmp/got && mv /tmp/got /tmp/rustup-init \
 && npm install -g --silent corepack && corepack enable && rm -rf /root/.npm

# The person inside. Docker and root are theirs: the machine is the boundary.
RUN userdel --remove ubuntu 2>/dev/null && useradd --create-home --uid 1000 --shell /bin/bash --groups sudo,docker user \
 && echo 'user ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/user && chmod 440 /etc/sudoers.d/user \
 && sudo -u user /tmp/rustup-init -y -q --profile minimal -c clippy -c rustfmt >/dev/null && rm /tmp/rustup-init \
 && ln -s /home/user/.cargo/bin/* /usr/local/bin/ \
 && install -d -o user -g user /work

# Databases are here and off: a repository's setup starts the one it uses.
# The timers would wake a sandbox for nobody.
RUN systemctl disable -q postgresql mysql redis-server \
 && systemctl mask -q apt-daily.timer apt-daily-upgrade.timer man-db.timer motd-news.timer \
      e2scrub_all.timer fstrim.timer systemd-networkd-wait-online.service \
 && systemctl enable -q docker systemd-timesyncd \
 && systemctl set-default -q multi-user.target \
 && printf 'LANG=en_US.UTF-8\n' > /etc/default/locale \
 && rm -f /usr/sbin/policy-rc.d /etc/machine-id /var/lib/dbus/machine-id && touch /etc/machine-id

# One layer, so that what an earlier step deleted isn't downloaded.
FROM scratch
COPY --from=machine / /
ENV LANG=en_US.UTF-8 PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
LABEL org.opencontainers.image.source=https://github.com/amuxhq/amux
CMD ["/bin/bash"]
