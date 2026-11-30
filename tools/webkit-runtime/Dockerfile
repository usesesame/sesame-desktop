FROM ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b

ARG APT_SNAPSHOT
ENV DEBIAN_FRONTEND=noninteractive

RUN test -n "$APT_SNAPSHOT" \
 && apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && sed -i 's/^Types: deb$/Types: deb deb-src/' /etc/apt/sources.list.d/ubuntu.sources \
 && apt-get -o APT::Snapshot="$APT_SNAPSHOT" update \
 && apt-get -o APT::Snapshot="$APT_SNAPSHOT" build-dep -y webkit2gtk \
 && apt-get -o APT::Snapshot="$APT_SNAPSHOT" install -y --no-install-recommends ca-certificates cmake gnupg ninja-build xz-utils \
 && rm -rf /var/lib/apt/lists/*

COPY build-inside.sh webkitgtk-signing-key.asc /opt/recipe/
RUN chmod 0755 /opt/recipe /opt/recipe/build-inside.sh && chmod 0644 /opt/recipe/webkitgtk-signing-key.asc
WORKDIR /work
