# syntax=docker/dockerfile:1

# Matches rust-toolchain.toml, so the build does not download another toolchain.
FROM rust:1.101.0-slim-bookworm AS build
WORKDIR /src
COPY . .
# The cache mounts keep the registry and compiled dependencies between builds; the binary
# is copied out because the target directory is not part of the image.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
    && cp target/release/ouraring-api-exporter /ouraring-api-exporter
# The image has no shell, so the state directory is made here. A new volume mounted on it
# takes its owner, so the exporter can write token files.
RUN mkdir /state

# glibc and CA certificates (reqwest and rumqttc verify TLS against the system store), no
# shell, runs as uid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /ouraring-api-exporter /usr/local/bin/ouraring-api-exporter
COPY --from=build --chown=65532:65532 /state /state
# Mount the configuration here, and set state_dir: /state with a persistent volume there.
ENV CONFIGURATION_FILE_PATH=/etc/oura-exporter/configuration.yaml
# Admin page and metrics. Both listen on 127.0.0.1 unless the configuration says otherwise.
EXPOSE 8081 9464
ENTRYPOINT ["/usr/local/bin/ouraring-api-exporter"]
