#
# spec file for package auga
#
# Copyright (c) 2026 SUSE LLC and contributors
#
# All modifications and additions to the file contributed by third parties
# remain the property of their copyright owners, unless otherwise agreed
# upon. The license for this file, and modifications and additions to the
# file, is the same license as for the pristine package itself (unless the
# license for the pristine package is not an Open Source License, in which
# case the license is the MIT License). An "Open Source License" is a
# license that conforms to the Open Source Definition (Version 1.9)
# published by the Open Source Initiative.

# Please submit bugfixes or comments via http://bugs.opensuse.org/
#

Name:           auga
Version:        0.1.1
Release:        0
Summary:        Magnifier, colour picker, key HUD and OSD in Rust, GTK4 and GNU Guile Scheme
License:        MIT
URL:            https://github.com/jjba23/auga
Source0:        %{name}-%{version}.tar.gz
BuildRequires:  cargo
BuildRequires:  gcc
BuildRequires:  pkgconfig
BuildRequires:  pkgconfig(glib-2.0)
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(gtk4-layer-shell-0)
BuildRequires:  pkgconfig(guile-3.0)
BuildRequires:  rust
# The shared libraries are rpm's to name: its ELF dependency generator
# writes the soname requires, and the package that provides one is called
# libgtk-4-1 on openSUSE and gtk4 on Fedora.  The two here are the
# runtime pieces that carry no soname.
Requires:       guile
Requires:       hicolor-icon-theme
Recommends:     grim
Recommends:     pulseaudio-utils

%description
Auga draws the overlays a desktop reaches for while presenting: a magnifying
lens that follows the pointer, a full-screen zoom, a colour picker with a
magnified pixel grid, a HUD that shows the keys being pressed, and the
macOS-style card a volume or brightness change asks for.

Its palette, placement, keys and timings are described in a GNU Guile Scheme
settings file that auga evaluates itself with libguile.  It belongs to no
shell, bar or desktop environment: the overlays are GTK4 layer-shell surfaces,
and a compositor without wlr-layer-shell gets plain windows.

%prep
%autosetup

%build
# rpm 4.20 and later extract into a per-package build directory and leave
# the working directory there; older versions leave it one level above.
[ -d %{name}-%{version} ] && cd %{name}-%{version} || true

# `cargo build' fetches crates.io, which an OBS build cannot reach: vendor the
# registry (the cargo_vendor service, or cargo vendor plus a .cargo/config.toml
# source replacement) and add --offline to this command and to %check.
cargo build --release --locked --bin auga

%check
# rpm 4.20 and later extract into a per-package build directory and leave
# the working directory there; older versions leave it one level above.
[ -d %{name}-%{version} ] && cd %{name}-%{version} || true

# The tests find the source tree's scheme/ through the debug build's
# manifest directory; spell the path out for Guile as well, so the check
# does not depend on which profile the test binary was built with.
export GUILE_LOAD_PATH="$PWD/scheme${GUILE_LOAD_PATH:+:$GUILE_LOAD_PATH}"
cargo test --locked

%install
# rpm 4.20 and later extract into a per-package build directory and leave
# the working directory there; older versions leave it one level above.
[ -d %{name}-%{version} ] && cd %{name}-%{version} || true

# One installer for every recipe: scripts/install.sh stages the binary, the
# (auga config) settings language, the documents, the logo and the licence.
scripts/install.sh --prefix /usr --destdir %{buildroot} --no-build

%files
%license %{_datadir}/licenses/%{name}/LICENSE
%{_datadir}/doc/%{name}
%{_bindir}/auga
%dir %{_datadir}/guile
%dir %{_datadir}/guile/site
%dir %{_datadir}/guile/site/3.0
%{_datadir}/guile/site/3.0/auga

%changelog
* Tue Dec 15 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.1.1
- auga 0.1.1 makes the overlays follow the screens they are on: the lens, the
  zoom and the picker capture and draw on one resolved monitor (the #:output
  connector when it is connected, the display's first monitor otherwise) and
  take a fresh capture when a resolution or scale changes; every card is placed
  again and remapped when monitors connect, go or change, so it lands in the
  corner of the new output.  The settings file and its stylesheet are watched by
  path even before they exist, the stylesheet is re-applied on every save, and
  the key reader starts and retires with #:key-hud?.  README.org is proper Org
  (org-lint clean, HTML export checked) with a section on monitors, resolution
  and scale, and no comparison with another operating system anywhere.
