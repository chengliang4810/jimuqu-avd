FROM node:24-bookworm-slim AS frontend
WORKDIR /web
COPY web/package*.json ./
RUN npm ci
COPY web/ .
RUN npm run build

FROM rust:bookworm AS builder
WORKDIR /build
COPY Cargo.* ./
COPY src src
RUN cargo build --locked --release

FROM rust:bookworm AS fnos-core
WORKDIR /core
RUN apt-get update && apt-get install -y --no-install-recommends clang libclang-dev cmake
RUN curl -fsSL --retry 3 https://codeload.github.com/concord-net/concord/tar.gz/refs/tags/v0.1.1%2B3 -o core.tar.gz && \
    echo '9d957ac76f898ff7598524f46b77ef1a123cc62bc8f32534592405622836ec6b  core.tar.gz' | sha256sum -c - && \
    tar -xzf core.tar.gz --strip-components=1 --exclude='*/rust-toolchain.toml' && \
    cargo build --locked --release -p concord-desktop

FROM builder AS fnos-pack
RUN curl -fsSL --retry 3 https://static2.fnnas.com/fnpack/fnpack-1.3.4-linux-amd64 -o /usr/local/bin/fnpack && \
    echo 'f1c8579c161b4dea79cbe193343a32a52b238a77312c73ade7672880408a0269  /usr/local/bin/fnpack' | sha256sum -c - && \
    chmod 755 /usr/local/bin/fnpack
COPY --from=fnos-core /core/target/release/concord core/target/release/concord
COPY --from=fnos-core /core/LICENSE core/LICENSE
COPY --from=frontend /web/dist web/dist
COPY packaging/fpk-native packaging/fpk-native
COPY scripts/pack-fpk-native.sh scripts/
RUN bash scripts/pack-fpk-native.sh

FROM scratch AS fnos
COPY --from=fnos-pack /build/dist/fpk/ /

FROM builder AS runtime-assets
ARG TARGETARCH
RUN case "$TARGETARCH" in amd64) arch=x86_64;; arm64) arch=aarch64;; *) exit 1;; esac && \
    base=https://github.com/concord-net/concord/releases/download/v0.1.1%2B3 && \
    name=concord-v0.1.1.3-$arch-unknown-linux-gnu && \
    curl -fsSLO "$base/$name" && curl -fsSLO "$base/SHA256SUMS" && \
    grep " $name$" SHA256SUMS | sha256sum -c - && install "$name" /build/concord

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates ffmpeg libssl3 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=runtime-assets /build/target/release/avd /build/concord ./
COPY --from=frontend /web/dist web/dist
EXPOSE 9860
ENTRYPOINT ["/app/avd","--bind","0.0.0.0:9860"]
