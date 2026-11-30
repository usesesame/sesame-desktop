FROM ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b

ARG APT_SNAPSHOT
ENV DEBIAN_FRONTEND=noninteractive

RUN test -n "$APT_SNAPSHOT" \
 && sed -i \
      -e 's/^Types: deb$/Types: deb deb-src/' \
      -e 's#^URIs: http://\(archive\|security\)\.ubuntu\.com/ubuntu/$#URIs: https://snapshot.ubuntu.com/ubuntu/'"$APT_SNAPSHOT"'/#' \
      /etc/apt/sources.list.d/ubuntu.sources \
 && ! grep -v "^URIs: https://snapshot.ubuntu.com/ubuntu/$APT_SNAPSHOT/$" /etc/apt/sources.list.d/ubuntu.sources | grep -q '^URIs:' \
 && apt-get -o Acquire::https::Verify-Peer=false update \
 && apt-get -o Acquire::https::Verify-Peer=false install -y --no-install-recommends ca-certificates \
 && apt-get update \
 && apt-get build-dep -y webkit2gtk \
 && apt-get install -y --no-install-recommends cmake gnupg ninja-build xz-utils \
 && rm -rf /var/lib/apt/lists/*

COPY build-inside.sh webkitgtk-signing-key.asc /opt/recipe/
RUN chmod 0755 /opt/recipe /opt/recipe/build-inside.sh && chmod 0644 /opt/recipe/webkitgtk-signing-key.asc
WORKDIR /work
