# syntax=docker/dockerfile:1

FROM ghcr.io/goreleaser/nfpm:v2.48.0 AS nfpm

FROM rust:1.95.0-bookworm AS build
ARG TARGETARCH
WORKDIR /src

RUN apt-get update \
    && apt-get install -y --no-install-recommends libgtk-3-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock build.rs ./
COPY src/ src/
RUN --mount=type=cache,id=rokku-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=rokku-cargo-target-${TARGETARCH},target=/src/target,sharing=locked \
    cargo build --locked --release --package rokku --bin rokku \
    && install -Dm755 target/release/rokku /opt/rokku/rokku \
    && cargo pkgid --locked --offline --package rokku > /opt/rokku/pkgid

FROM build AS package
ARG TARGETARCH
ARG PACKAGE_RELEASE=1
ARG SOURCE_DATE_EPOCH
RUN apt-get update \
    && apt-get install -y --no-install-recommends dpkg-dev rpm desktop-file-utils \
    && rm -rf /var/lib/apt/lists/*

COPY --from=nfpm /usr/bin/nfpm /usr/local/bin/nfpm
WORKDIR /opt/rokku
COPY packaging/nfpm.yaml packaging/package-linux.sh packaging/rokku.desktop ./
COPY src/assets/rokku.png ./
RUN sh ./package-linux.sh "$TARGETARCH" "$PACKAGE_RELEASE"

FROM scratch AS deb
COPY --from=package /out/deb/ /

FROM scratch AS rpm
COPY --from=package /out/rpm/ /

FROM scratch AS packages
COPY --from=deb / /
COPY --from=rpm / /
