# A disposable Omarchy shell, without installing the desktop or its services.
FROM archlinux:base-devel@sha256:4ae23828f35c51930f5c86bb48832100e371907cd9762bd1a1ff5dcee6dae062
RUN pacman -Syu --noconfirm --needed sway grim wtype sqlite python python-dbus python-gobject dbus nodejs jq lua \
    quickshell vulkan-swrast mesa ttf-dejavu libxkbcommon-x11 just git qt6-5compat \
    && useradd -m tester
RUN curl -fsSL --retry 3 https://pkgs.omarchy.org/stable/x86_64/omarchy-4.6.1-1-x86_64.pkg.tar.zst -o /tmp/omarchy.pkg \
    && echo '0294d1b43e32a8c21c95ebffa4f2f0bf5590495639206a5df25fa17f8ea2ae77  /tmp/omarchy.pkg' | sha256sum -c - \
    && bsdtar -C / -xf /tmp/omarchy.pkg usr/share/omarchy usr/bin/omarchy usr/bin/omarchy-plugin-validate usr/bin/omarchy-theme-set-templates usr/bin/omarchy-theme-color usr/bin/omarchy-theme-set-glass \
    && rm /tmp/omarchy.pkg
# Sway ships a scheduling capability unavailable in unprivileged containers.
RUN setcap -r /usr/bin/sway
ENV OMARCHY_PATH=/usr/share/omarchy HOME=/home/tester
USER tester
WORKDIR /repo
