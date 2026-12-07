# The build image for the Go target's own builds and tests: Cognate's dev image (Rust, PHP, Composer) plus
# one pinned Go toolchain. Built on the build machine as cognate-go-dev:<n>; nothing here is published.
#
#   docker build -t cognate-go-dev:1 docker/cognate-go-dev
#
# Go: the version go.laravel.com v0.2.0's go.mod needs (go 1.27; the module uses generic methods),
# at the patch release current when it was pinned. The checksum is go.dev/dl's for this archive.
FROM cognate-dev:1

ARG GO_VERSION=1.27.4
ARG GO_SHA256=7226736c2339719cda28fbf3a54d71aa63bcefe376e98cef00034268dab24840

RUN set -eu; \
    url="https://dl.google.com/go/go${GO_VERSION}.linux-amd64.tar.gz"; \
    if command -v curl >/dev/null 2>&1; then curl -fsSL -o /tmp/go.tgz "$url"; \
    else wget -q -O /tmp/go.tgz "$url"; fi; \
    echo "${GO_SHA256}  /tmp/go.tgz" | sha256sum -c -; \
    rm -rf /usr/local/go; \
    tar -C /usr/local -xzf /tmp/go.tgz; \
    rm /tmp/go.tgz; \
    /usr/local/go/bin/go version

# GOTOOLCHAIN=local: never download another toolchain. GOFLAGS=-mod=readonly and an empty
# GONOSUMDB: every module comes through the proxy and is checked against go.sum and sum.golang.org.
ENV PATH=/usr/local/go/bin:/root/go/bin:$PATH \
    GOTOOLCHAIN=local \
    GOTELEMETRY=off \
    GOFLAGS=-mod=readonly \
    GOPROXY=https://proxy.golang.org \
    GOSUMDB=sum.golang.org \
    GONOSUMDB= \
    GOPRIVATE= \
    CGO_ENABLED=0
