# The Kalahari operator: one static binary on distroless, non-root,
# for linux/amd64 and linux/arm64.

# Cross-compilation helpers: the Rust stage runs on the build machine and
# targets the image's architecture (no emulation).
FROM --platform=$BUILDPLATFORM tonistiigi/xx:1.10.0 AS xx

FROM --platform=$BUILDPLATFORM rust:1-alpine AS build
COPY --from=xx / /
RUN apk add --no-cache clang lld cmake make perl
ARG TARGETPLATFORM
RUN xx-apk add --no-cache musl-dev gcc
# FEATURES=--no-default-features builds the core alone (no KalahariCluster).
ARG FEATURES=
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN CARGO_PROFILE_RELEASE_STRIP=symbols xx-cargo build --release --locked --target-dir target $FEATURES \
    && cp target/$(xx-cargo --print-target-triple)/release/kalahari-operator /kalahari-operator \
    && xx-verify --static /kalahari-operator

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /kalahari-operator /kalahari-operator
USER 65532:65532
ENTRYPOINT ["/kalahari-operator"]
