# What thrivePaint is built and tried out in: Debian 13, its own compiler and GTK, and a
# headless desktop (labwc) to press buttons on. `docker build -t thrivepaint-rig:test .`
FROM debian:trixie
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
  rustc cargo gcc g++ pkg-config libgtk-4-dev ca-certificates git \
  libheif-dev libheif-plugin-aomenc libheif-plugin-x265 libjxl-dev libwebp-dev libtiff-dev libjpeg62-turbo-dev liblcms2-dev \
  libassimp-dev libocct-data-exchange-dev libocct-ocaf-dev \
  labwc wlr-randr wlrctl grim wtype wl-clipboard dbus procps \
  fonts-dejavu-core fonts-inter fonts-noto-color-emoji adwaita-icon-theme librsvg2-common libgl1-mesa-dri mesa-vulkan-drivers \
  python3 python3-numpy python3-pil desktop-file-utils && useradd -u 1000 -m thrive && rm -rf /var/lib/apt/lists/*
# Manifold (Apache 2.0) cuts solids and puts them together. Debian doesn't have it, so it is built here
# from its makers' own file and becomes part of the one program that uses it.
RUN apt-get update && apt-get install -y --no-install-recommends curl cmake make libtbb-dev && rm -rf /var/lib/apt/lists/* && \
  mkdir /tmp/m && cd /tmp/m && \
  curl -fsSLo m.tar.gz https://github.com/elalish/manifold/releases/download/v4.0.0/manifold-4.0.0.tar.gz && \
  echo "97d9086a644211ae4baca6e4e4fd48ad4aea0450c8e704f058a98b6350457da2  m.tar.gz" | sha256sum -c && \
  tar xzf m.tar.gz --strip-components=1 && \
  cmake -B b -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/opt/manifold -DBUILD_SHARED_LIBS=OFF -DMANIFOLD_PAR=ON -DMANIFOLD_TEST=OFF -DMANIFOLD_CBIND=OFF && \
  make -C b -j8 install && cp LICENSE AUTHORS /opt/manifold/ && cd / && rm -r /tmp/m
ENV CARGO_HOME=/build/cargo CARGO_TARGET_DIR=/build/target
# JPEG XR: Microsoft's own codec (jxrlib, BSD), as Debian has it.
RUN apt-get update && apt-get install -y --no-install-recommends libjxr-dev && rm -rf /var/lib/apt/lists/*
