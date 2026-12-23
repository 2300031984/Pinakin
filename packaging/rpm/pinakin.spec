# Pinakin for Fedora and openSUSE (D93, D94). Build it with
# packaging/build-package.sh rpm, which builds from the release's source
# tarball (D102); or by hand, with that tarball in the current folder:
#
#   rpmbuild -bb --define "_sourcedir $PWD" packaging/rpm/pinakin.spec
#
# Package names were checked in Fedora 44 and 45, openSUSE Tumbleweed and
# Leap 16.0. GStreamer and its encoders are never bundled: they come from
# the distro.

# Release builds of Rust code carry no debug info to split out.
%global debug_package %{nil}

# COPR's builders have no network, so .copr/Makefile switches this on and
# adds the crates as a second tarball (D108).
%bcond_with vendored

# openSUSE leaves %%dist empty, which gave the Tumbleweed and Leap rpms the
# same file name. Use the dist tags mock and COPR give them (D102): .suse.tw
# on Tumbleweed, .suse.lp160 on Leap 16.0. COPR sets its own.
%if 0%{?suse_version}
%if "%{?dist}" == ""
%global dist %(. /etc/os-release; case "$ID" in (opensuse-tumbleweed) echo .suse.tw ;; (opensuse-leap) echo ".suse.lp$(echo "$VERSION_ID" | tr -d .)" ;; esac)
%endif
%endif

Name:           pinakin
Version:        0.1.0
Release:        1%{?dist}
Summary:        Screenshots and screen recordings for Wayland, for you and your AI agents
License:        MIT OR Apache-2.0
URL:            https://github.com/youngoat911/pinakin
# The tarball the release workflow attaches to each release (D102).
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}.tar.gz
%if %{with vendored}
Source1:        %{name}-%{version}-vendor.tar.xz
%endif

BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
BuildRequires:  gcc
BuildRequires:  pkgconfig(gstreamer-1.0)
BuildRequires:  pkgconfig(gstreamer-app-1.0)
BuildRequires:  pkgconfig(gstreamer-video-1.0)
BuildRequires:  pkgconfig(gstreamer-allocators-1.0)
BuildRequires:  pkgconfig(gtk+-3.0)
BuildRequires:  pkgconfig(webkit2gtk-4.1)
BuildRequires:  pkgconfig(libsoup-3.0)
BuildRequires:  desktop-file-utils
BuildRequires:  systemd-rpm-macros

Requires:       xdg-desktop-portal
%if 0%{?suse_version}
# GL elements are in -base; h264parse, VA and openh264enc are in -bad.
Requires:       gstreamer-plugins-base
Requires:       gstreamer-plugins-good
Requires:       gstreamer-plugins-bad
Requires:       gstreamer-plugin-pipewire
# The tray icon library, loaded at run time.
Requires:       libayatana-appindicator3-1
%else
Requires:       gstreamer1-plugins-base
Requires:       gstreamer1-plugins-good
Requires:       gstreamer1-plugins-bad-free
Requires:       pipewire-gstreamer
Requires:       libayatana-appindicator-gtk3
# openh264enc and openh264dec. The library comes from Fedora's Cisco
# repository, which is on by default. x264enc is in RPM Fusion only.
Recommends:     gstreamer1-plugin-openh264
%endif

%description
Pinakin takes screenshots and records the screen on Wayland compositors
(Hyprland, niri, COSMIC) through the desktop portal. AI agents such as
Claude Code and Codex can capture the screen over MCP, with private mode,
per-agent approval, scoped captures and an audit log. It has a desktop app
with a tray icon, and a daemon that runs as a systemd user service.

%prep
%autosetup -n %{name}-%{version} %{?with_vendored:-a1}
%if %{with vendored}
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF
%endif

%build
cargo build --release --locked %{?with_vendored:--offline} -p pinakin-cli -p pinakin-app

%install
packaging/stage.sh %{buildroot}

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.youngoat911.pinakin.desktop
%{buildroot}%{_bindir}/pinakin --version

%files
%license LICENSE-MIT LICENSE-APACHE
%doc README.md
%{_bindir}/pinakin
%{_bindir}/pinakin-app
%{_datadir}/applications/io.github.youngoat911.pinakin.desktop
%{_datadir}/icons/hicolor/*/apps/pinakin.png
%{_userunitdir}/pinakin.service
%{_datadir}/pinakin/
%if 0%{?suse_version}
%dir %{_datadir}/icons/hicolor
%dir %{_datadir}/icons/hicolor/*
%dir %{_datadir}/icons/hicolor/*/apps
%endif

%changelog
* Wed Dec 23 2026 Pinakin contributors - 0.1.0-1
- First package
