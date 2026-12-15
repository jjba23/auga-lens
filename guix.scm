;; auga -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
;;
;; SPDX-License-Identifier: MIT
;; Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

(use-modules (guix packages)
             (guix gexp)
             (guix git-download)
             (guix import crate)
             (guix build-system cargo)
             ((guix licenses)
              #:prefix license:)
             (gnu packages guile)
             (gnu packages gtk)
             (gnu packages pkg-config))

(define %source-dir
  (dirname (current-filename)))

(define-public auga
  (package
    (name "auga")
    (version "0.1.0")
    (source
     (local-file %source-dir
                 #:recursive? #t
                 #:select? (git-predicate %source-dir)))
    (build-system cargo-build-system)
    (arguments
     '(#:cargo-package-crates '()
       #:install-source? #f
       #:tests? #t
       #:phases
       (modify-phases %standard-phases
         (replace 'check
           (lambda* (#:key tests? #:allow-other-keys)
             (when tests?
               (setenv "HOME" (getcwd))
               (setenv "XDG_RUNTIME_DIR" (getcwd))
               (invoke "cargo" "test" "--locked"))))
         (replace 'install
           (lambda* (#:key outputs #:allow-other-keys)
             (let ((out (assoc-ref outputs "out")))
               (install-file "target/release/auga"
                             (string-append out "/bin"))
               ;; The settings language, where `scheme_paths` looks for it.
               (copy-recursively "scheme/auga"
                                 (string-append out
                                                "/share/guile/site/3.0/auga"))
               (install-file "README.org"
                             (string-append out "/share/doc/auga"))
               (install-file "NEWS.org"
                             (string-append out "/share/doc/auga"))
               (install-file "assets/auga.svg"
                             (string-append out "/share/doc/auga/assets"))
               (install-file "LICENSE"
                             (string-append out "/share/licenses/auga"))))))))
    (native-inputs (list pkg-config))
    (inputs
     (append
      (cargo-inputs-from-lockfile "Cargo.lock")
      (list gtk gtk4-layer-shell wayland guile-3.0)))
    (home-page "https://github.com/jjba23/auga")
    (synopsis "Magnifier, colour picker, key HUD and OSD for GTK4 Wayland desktops")
    (description
     "Auga draws the overlays a desktop reaches for while presenting: a
magnifying lens that follows the pointer, a full-screen zoom, a colour picker
with a magnified pixel grid, a HUD that shows the keys being pressed, and the
macOS-style card a volume or brightness change asks for.  It is configured with
its own Scheme settings, evaluated in-process by libguile.")
    (license license:expat)))

auga
