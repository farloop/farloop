# The computer's side of Farloop (the daemon and scripts/fake-cli.py) on Linux, for trying
# the iOS app in the simulator. See linux-computer.sh for why it has to be another machine.
# Build from the repository root: docker build -f apps/ios/dev/computer.Dockerfile .
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p farloop

FROM alpine:3
RUN apk add --no-cache python3 socat ca-certificates
COPY --from=build /src/target/release/farloop /usr/local/bin/farloop
COPY scripts /opt/farloop/scripts
ENV FARLOOP=/usr/local/bin/farloop FARLOOP_HOME=/tmp/farloop-dev
