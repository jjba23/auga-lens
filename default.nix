# auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
#
# SPDX-License-Identifier: MIT
# Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

{
  lib,
  rustPlatform,
  pkg-config,
  gtk4,
  gtk4-layer-shell,
  wayland,
  guile_3_0,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "auga-lens";
  version = "0.1.2";

  src = lib.cleanSourceWith {
    src = ./.;
    filter =
      path: type:
      let
        base = baseNameOf (toString path);
      in
      !(builtins.elem (toString path) [ (toString ./target) ])
      && !(builtins.elem base [ "result" "dist" ".direnv" ])
      && lib.cleanSourceFilter path type;
  };

  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ pkg-config ];
  # Guile is linked in: AugaLens evaluates its own Scheme settings.
  buildInputs = [
    gtk4
    gtk4-layer-shell
    wayland
    guile_3_0
  ];

  doCheck = true;

  checkPhase = ''
    runHook preCheck

    export HOME=$TMPDIR
    export XDG_RUNTIME_DIR=$TMPDIR

    cargo test --locked

    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall

    install -Dm755 target/release/auga-lens $out/bin/auga-lens

    # The settings language, installed where `scheme_paths` looks for it.
    install -d $out/share/guile/site/3.0
    cp -R scheme/auga-lens $out/share/guile/site/3.0/auga-lens

    install -Dm644 README.org $out/share/doc/auga-lens/README.org
    install -Dm644 NEWS.org $out/share/doc/auga-lens/NEWS.org
    install -Dm644 assets/auga-lens.svg $out/share/doc/auga-lens/assets/auga-lens.svg
    install -Dm644 LICENSE $out/share/licenses/auga-lens/LICENSE

    runHook postInstall
  '';

  meta = with lib; {
    description = "A magnifying lens, colour picker, key HUD and volume/brightness OSD for GTK4 Wayland desktops";
    homepage = "https://github.com/jjba23/auga-lens";
    license = licenses.mit;
    mainProgram = "auga-lens";
    platforms = platforms.linux;
  };
})
