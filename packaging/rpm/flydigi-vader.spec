Name:           flydigi-vader
Version:        0.2.2
Release:        1%{?dist}
Summary:        Flydigi Vader 4 Pro Linux driver and Space Station UI
License:        MIT
URL:            https://github.com/JochemKuipers/flydigi-spacestation-linux
Source0:        %{name}-%{version}.tar.gz
BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  pkgconfig
BuildRequires:  fontconfig-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  libxcb-devel
BuildRequires:  mesa-libGL-devel
BuildRequires:  qt6-qtbase-devel
BuildRequires:  qt6-qtdeclarative-devel

%description
Metapackage split into flydigi-vader4d and flydigi-spacestation.

%package -n flydigi-vader4d
Summary:        Userspace DInput driver for Flydigi Vader 4 Pro
Requires:       systemd, udev

%description -n flydigi-vader4d
Provides a uinput gamepad and Unix control socket for the Flydigi Vader 4 Pro.

%package -n flydigi-spacestation
Summary:        Flydigi Space Station for Linux (Vader 4 Pro)
Requires:       flydigi-vader4d, fontconfig, libxkbcommon, libxcb, mesa-libGL
Obsoletes:      vader-companion < 0.2.0
Provides:       vader-companion = %{version}-%{release}

%description -n flydigi-spacestation
Slint desktop app to configure lighting, feel, buttons, and firmware.

%prep
%autosetup -n flydigi-spacestation-linux-%{version}

%build
./packaging/stage.sh driver --force-build --out %{_builddir}/stage-driver
./packaging/stage.sh companion --out %{_builddir}/stage-companion

%install
rm -rf %{buildroot}
mkdir -p %{buildroot}
cp -a %{_builddir}/stage-driver/. %{buildroot}/
cp -a %{_builddir}/stage-companion/. %{buildroot}/

%files -n flydigi-vader4d
%doc README.md
/usr/bin/flydigi-vader4d
/usr/lib/systemd/user/flydigi-vader4d.service
/usr/lib/udev/rules.d/69-flydigi-vader4-hide-raw.rules
/usr/lib/udev/rules.d/99-flydigi-vader4.rules
/usr/share/doc/flydigi-vader4d/

%files -n flydigi-spacestation
/usr/bin/flydigi-spacestation
/usr/bin/vader-companion
/usr/share/applications/flydigi-spacestation.desktop
/usr/share/icons/hicolor/scalable/apps/flydigi-spacestation.svg
/usr/share/flydigi-spacestation/
/usr/share/doc/flydigi-spacestation/

%post -n flydigi-vader4d
udevadm control --reload-rules >/dev/null 2>&1 || :
udevadm trigger >/dev/null 2>&1 || :
echo "Enable the driver with: systemctl --user enable --now flydigi-vader4d.service"

%changelog
* Mon Dec 07 2026 jochem-kuipers <jochem@localhost> - 0.2.2-1
- Retry GetDeviceInfo over dongle so fw/battery populate.

* Mon Dec 07 2026 jochem-kuipers <jochem@localhost> - 0.2.1-1
- Fix makepkg LTO/ring; driver-only stage; Qt6 for Slint native widgets.

* Mon Dec 07 2026 jochem-kuipers <jochem@localhost> - 0.2.0-1
- Rust rewrite: flydigi-vader4d + flydigi-spacestation; drop Python packaging.

* Mon Dec 07 2026 jochem-kuipers <jochem@localhost> - 0.1.4-1
- Keep control socket alive while waiting for a pad; detect XInput Flydigi
  and hint to switch to DInput (FN+A / blue LED).

* Sun Oct 25 2026 jochem-kuipers <jochem@localhost> - 0.1.3-1
- OTA start+finish so flashes do not leave the pad wedged; Companion can
  recover stuck update sessions; Windows VM capture tooling for SS USB traces.

* Sun Oct 25 2026 jochem-kuipers <jochem@localhost> - 0.1.2-1
- ACK-gated config writes so onboard remaps persist across reconnect.

* Sun Oct 25 2026 jochem-kuipers <jochem@localhost> - 0.1.1-1
- Move flydigi-ctl into flydigi.ctl so driver no longer ships site-packages/app.

* Sun Oct 25 2026 jochem-kuipers <jochem@localhost> - 0.1.0-1
- Initial package split: flydigi-vader4d + vader-companion.
