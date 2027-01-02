#
# spec file for package auga-lens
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

Name:           auga-lens
Version:        0.4.0
Release:        0
Summary:        Magnifier, colour picker, key HUD and OSD in Rust, GTK4 and GNU Guile Scheme
License:        MIT
URL:            https://github.com/jjba23/auga-lens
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
AugaLens draws the overlays a desktop reaches for while presenting: a magnifying
lens that follows the pointer, a full-screen zoom, a colour picker with a
magnified pixel grid, a HUD that shows the keys being pressed, and the
frosted card a volume or brightness change asks for.

Its palette, placement, keys and timings are described in a GNU Guile Scheme
settings file that AugaLens evaluates itself with libguile.  It belongs to no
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
cargo build --release --locked --bin auga-lens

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
# (auga-lens config) settings language, the documents, the logo and the licence.
scripts/install.sh --prefix /usr --destdir %{buildroot} --no-build

%files
%license %{_datadir}/licenses/%{name}/LICENSE
%{_datadir}/doc/%{name}
%{_bindir}/auga-lens
%dir %{_datadir}/guile
%dir %{_datadir}/guile/site
%dir %{_datadir}/guile/site/3.0
%{_datadir}/guile/site/3.0/auga-lens

%changelog
* Sat Jan 02 2027 Josep Bigorra <jjbigorra@gmail.com> - 0.4.0
- auga-lens 0.4.0 adds the now-playing card.  The resident daemon watches the session's MPRIS player over D-Bus — read with GIO, so there is nothing new to install and no playerctl to run — and draws a card when the track or the play state changes: the play state in the accent colour, the title where a level would be, "Now Playing" under it, and the artists and album in one line.  A player that repeats its own metadata draws nothing, and what was playing when the daemon started is noted, not drawn.  auga-lens --osd media asks the player what is on right now, #:watch-media? turns the watcher off on its own and #:media-player names the one player to follow when a session has more than one.  The headless check now drives that card against a fake MPRIS player on its private session bus, writes its settings files atomically and waits for the brightness card to time out before it reads the key HUD back, so the check passes on a machine faster than the one it was written on; the version badge and the README's examples now say 0.4.0.
* Sat Jan 02 2027 Josep Bigorra <jjbigorra@gmail.com> - 0.3.0
- Guix fixes.  manifest.scm and guix.scm name wayland and util-linux without importing the modules that define them, (gnu packages freedesktop) and (gnu packages linux), so both files stopped at an unbound variable before a single derivation was made; with the imports in place, guix shell -m manifest.scm and guix build -f guix.scm evaluate again, and the crate builds against GTK 4.22, gtk4-layer-shell 1.3 and Guile 3.0 out of that manifest.  Nothing in the binary, the settings language, the command line or the settings keys changed.
* Tue Dec 15 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.2.0
- auga-lens 0.2.0 is the AugaLens release: the repository, command, crate, Scheme module, config path, application id and D-Bus interface, layer namespaces, stylesheet classes and assets are renamed from auga to auga-lens (AugaLens in prose).  The command is auga-lens, the settings language is (auga-lens config), settings live in $XDG_CONFIG_HOME/auga-lens/settings.scm, the application id is org.jointhefreeworld.augalens, the layer namespaces are auga-lens-osd, auga-lens-keyhud, auga-lens-magnifier, auga-lens-zoom and auga-lens-picker, and the GitHub repository is github.com/jjba23/auga-lens.  There is no compatibility layer for the old names; the settings keys themselves did not change.  The demo GIF was recorded again with the AugaLens backdrop, and the docs, packaging recipes, Nix and Guix files and scripts follow the rename.