;; auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
;;
;; SPDX-License-Identifier: MIT
;; Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

;; The settings language.
;;
;; A settings file is Scheme that imports this module and says what the
;; magnifier, the key HUD and the OSD look like:
;;
;;   (use-modules (auga-lens config))
;;
;;   (auga-lens!
;;    #:material 'glass
;;    #:radius 22
;;    #:opacity 0.86
;;    #:shadow? #t
;;    #:key-hud-position 'bottom-right
;;    #:osd-position 'bottom-center)
;;
;; A keyword the file does not write keeps the default `(auga-lens-defaults)`
;; prints.  `#f` is a value like any other: it turns a boolean off, and names no
;; file or output for the keys that carry one.  A key this page does not know is
;; ignored, so a settings file written for a newer AugaLens still loads.
;;
;; What *is* checked is a value whose name is wrong: `#:lens-shape 'oval` is a
;; typo, and a lens that silently became a circle would hide it.  The error
;; names the key, the value it was given and the names it accepts.

(define-module (auga-lens config)
  #:use-module (ice-9 format)
  #:export (auga-lens!
            auga-lens-settings
            auga-lens-reset!
            auga-lens-defaults
            auga-lens-expand
            auga-lens-positions
            auga-lens-shapes
            auga-lens-formats
            auga-lens-layers
            auga-lens-materials))

;; ---------------------------------------------------------------------------
;; What the program knows
;; ---------------------------------------------------------------------------

(define %positions
  '(top-left top-right top-center bottom-left bottom-right bottom-center))

(define %shapes '(circle square))

(define %formats '(hex rgb hsl))

(define %layers '(background bottom top overlay))

(define %materials '(plain glass))

;; Every value a settings file keeps when it says nothing: the same ones the
;; program's own defaults have, spelled once so `(auga-lens-defaults)` can print them.
(define %defaults
  '((style-css . #f)
    (foreground . "#f2f0eb")
    (background . "#181b22")
    (accent . "#7aa2f7")
    (border-color . #f)
    (border-width . 1)
    (radius . 16)
    (opacity . 0.94)
    ;; What a card is made of, and whether it keeps room for a drop shadow.
    (material . plain)
    (shadow? . #f)
    (font . #f)
    (font-size . #f)
    (layer . overlay)
    (output . #f)
    (margin . 12)
    (top-margin . 12)
    ;; The lens the pointer drags around.
    (lens-size . 220)
    (lens-zoom . 2.5)
    (lens-shape . circle)
    (lens-border . 3)
    (lens-dim . 0.35)
    (lens-crosshair? . #t)
    ;; Full-screen zoom.
    (zoom-factor . 2)
    (zoom-min . 1.25)
    (zoom-max . 8)
    (zoom-step . 0.5)
    ;; The colour picker.
    (picker-zoom . 12)
    (picker-grid? . #t)
    (picker-format . hex)
    ;; The key HUD.
    (key-hud? . #t)
    (key-hud-position . bottom-right)
    (key-hud-size . 28)
    (key-hud-timeout . 1600)
    ;; The volume and brightness OSD.
    (osd? . #t)
    (osd-position . bottom-center)
    (osd-size . 240)
    (osd-timeout . 1400)
    (watch-brightness? . #t)
    (watch-volume? . #t)
    ;; The card the session's media player asks for: the track that is playing
    ;; is followed over MPRIS on the session bus, and `#:media-player` names the
    ;; one player to follow when the session has more than one.
    (watch-media? . #t)
    (media-player . #f)
    ;; The input devices the key HUD reads.  `#f` is every readable
    ;; `/dev/input/event*`; a path or a list of paths names its own.
    (input-devices . #f)
    ;; The two external programs a session may name.
    (capture-command . #f)
    (copy-command . #f)))

;; The settings this configuration describes, as the alist the Rust side
;; decodes.  `#f` until `auga-lens!` is called.
(define %settings #f)

;; A keyword the caller did not name.  It has to be distinguishable from every
;; value a settings file can write, so `#f` can still mean "off" or "unset".
(define %unset (list 'unset))

(define (%given? value) (not (eq? value %unset)))

;; ---------------------------------------------------------------------------
;; Errors a settings file deserves
;; ---------------------------------------------------------------------------

(define (%complain who message)
  (error (format #f "~a ~a" who message)))

(define (%names allowed)
  (string-join (map symbol->string allowed) " "))

(define (%name who value)
  (cond ((symbol? value) (string->symbol (string-downcase (symbol->string value))))
        ((string? value) (string->symbol (string-downcase value)))
        (else (%complain who (format #f "expects a name, not ~s" value)))))

(define (%checked who value allowed)
  (let ((name (%name who value)))
    (if (memq name allowed)
        name
        (%complain who (format #f "is '~a, which is not one of: ~a"
                               name (%names allowed))))))

(define (%boolean who value)
  (if (boolean? value)
      value
      (%complain who (format #f "expects #t or #f, not ~s" value))))

(define (%whole who value)
  (cond ((and (number? value) (exact? value) (integer? value) (>= value 0)) value)
        ((and (number? value) (real? value) (>= value 0)) (inexact->exact (round value)))
        (else (%complain who (format #f "expects a whole number, not ~s" value)))))

(define (%real who value)
  (if (and (number? value) (real? value) (>= value 0))
      value
      (%complain who (format #f "expects a non-negative number, not ~s" value))))

(define (%text who value)
  (cond ((string? value) value)
        ((symbol? value) (symbol->string value))
        (else (%complain who (format #f "expects a string, not ~s" value)))))

;; A leading `~' is the user's home directory: paths are written down by hand,
;; and a settings file should not need a shell to expand the one everybody types.
(define (auga-lens-expand path)
  (let ((home (getenv "HOME")))
    (if (and (string? path)
             home
             (or (string=? path "~")
                 (string-prefix? "~/" path)))
        (string-append home (substring path 1))
        path)))

;; A value that may be absent: `#f` names no file, no output, no font.
(define (%optional who value)
  (if (not value)
      #f
      (%text who value)))

(define (%optional-path who value)
  (let ((path (%optional who value)))
    (and path (auga-lens-expand path))))

;; A path or a list of paths, each with a leading `~' expanded: `#:input-devices
;; "/dev/input/event3"' reads one keyboard, and `#f' reads every readable one.
(define (%paths who value)
  (define (one path)
    (if (string? path)
        (auga-lens-expand path)
        (%complain who (format #f "expects paths, not ~s" path))))

  (cond ((not value) #f)
        ((or (string? value) (symbol? value)) (list (one (%text who value))))
        ((list? value) (map one value))
        (else (%complain who
                         (format #f "expects a path or a list of paths, not ~s"
                                 value)))))

;; ---------------------------------------------------------------------------
;; The names every name-valued key accepts
;; ---------------------------------------------------------------------------

(define (auga-lens-positions) %positions)
(define (auga-lens-shapes) %shapes)
(define (auga-lens-formats) %formats)
(define (auga-lens-layers) %layers)
(define (auga-lens-materials) %materials)

;; The values a settings file keeps when it says nothing.
(define (auga-lens-defaults) %defaults)

;; ---------------------------------------------------------------------------
;; The entry point
;; ---------------------------------------------------------------------------

(define* (auga-lens!
          #:key
          ;; The palette and material of every surface.
          (style-css %unset)
          (foreground %unset)
          (background %unset)
          (accent %unset)
          (border-color %unset)
          (border-width %unset)
          (radius %unset)
          (opacity %unset)
          ;; The material: a flat card, or frosted glass.
          (material %unset)
          (shadow? %unset)
          (font %unset)
          (font-size %unset)
          ;; Where a surface sits: its layer, its output, its gaps.
          (layer %unset)
          (output %unset)
          (margin %unset)
          (top-margin %unset)
          ;; The lens: how big it is, how much it magnifies, how it looks.
          (lens-size %unset)
          (lens-zoom %unset)
          (lens-shape %unset)
          (lens-border %unset)
          (lens-dim %unset)
          (lens-crosshair? %unset)
          ;; Full-screen zoom.
          (zoom-factor %unset)
          (zoom-min %unset)
          (zoom-max %unset)
          (zoom-step %unset)
          ;; The colour picker.
          (picker-zoom %unset)
          (picker-grid? %unset)
          (picker-format %unset)
          ;; The key HUD.
          (key-hud? %unset)
          (key-hud-position %unset)
          (key-hud-size %unset)
          (key-hud-timeout %unset)
          ;; The volume and brightness OSD, and what watches them.
          (osd? %unset)
          (osd-position %unset)
          (osd-size %unset)
          (osd-timeout %unset)
          (watch-brightness? %unset)
          (watch-volume? %unset)
          ;; What the session's media player is doing, over MPRIS.
          (watch-media? %unset)
          (media-player %unset)
          ;; The input devices the key HUD reads.
          (input-devices %unset)
          ;; The two external programs a session may name.
          (capture-command %unset)
          (copy-command %unset)
          #:allow-other-keys)
  (define (pick key given)
    (if (%given? given) given (cdr (assq key %defaults))))

  (set! %settings
        (list (cons 'style-css
                    (%optional-path "style-css" (pick 'style-css style-css)))
              (cons 'foreground (%text "foreground" (pick 'foreground foreground)))
              (cons 'background (%text "background" (pick 'background background)))
              (cons 'accent (%text "accent" (pick 'accent accent)))
              (cons 'border-color (%optional "border-color"
                                             (pick 'border-color border-color)))
              (cons 'border-width (%whole "border-width"
                                          (pick 'border-width border-width)))
              (cons 'radius (%whole "radius" (pick 'radius radius)))
              (cons 'opacity (%real "opacity" (pick 'opacity opacity)))
              (cons 'material (%checked "material" (pick 'material material) %materials))
              (cons 'shadow? (%boolean "shadow?" (pick 'shadow? shadow?)))
              (cons 'font (%optional "font" (pick 'font font)))
              (cons 'font-size (%optional "font-size" (pick 'font-size font-size)))
              (cons 'layer (%checked "layer" (pick 'layer layer) %layers))
              (cons 'output (%optional "output" (pick 'output output)))
              (cons 'margin (%whole "margin" (pick 'margin margin)))
              (cons 'top-margin (%whole "top-margin" (pick 'top-margin top-margin)))
              (cons 'lens-size (%whole "lens-size" (pick 'lens-size lens-size)))
              (cons 'lens-zoom (%real "lens-zoom" (pick 'lens-zoom lens-zoom)))
              (cons 'lens-shape (%checked "lens-shape"
                                          (pick 'lens-shape lens-shape)
                                          %shapes))
              (cons 'lens-border (%real "lens-border"
                                        (pick 'lens-border lens-border)))
              (cons 'lens-dim (%real "lens-dim" (pick 'lens-dim lens-dim)))
              (cons 'lens-crosshair? (%boolean "lens-crosshair?"
                                               (pick 'lens-crosshair? lens-crosshair?)))
              (cons 'zoom-factor (%real "zoom-factor"
                                        (pick 'zoom-factor zoom-factor)))
              (cons 'zoom-min (%real "zoom-min" (pick 'zoom-min zoom-min)))
              (cons 'zoom-max (%real "zoom-max" (pick 'zoom-max zoom-max)))
              (cons 'zoom-step (%real "zoom-step" (pick 'zoom-step zoom-step)))
              (cons 'picker-zoom (%real "picker-zoom"
                                        (pick 'picker-zoom picker-zoom)))
              (cons 'picker-grid? (%boolean "picker-grid?"
                                            (pick 'picker-grid? picker-grid?)))
              (cons 'picker-format (%checked "picker-format"
                                             (pick 'picker-format picker-format)
                                             %formats))
              (cons 'key-hud? (%boolean "key-hud?" (pick 'key-hud? key-hud?)))
              (cons 'key-hud-position (%checked "key-hud-position"
                                                (pick 'key-hud-position key-hud-position)
                                                %positions))
              (cons 'key-hud-size (%whole "key-hud-size"
                                          (pick 'key-hud-size key-hud-size)))
              (cons 'key-hud-timeout (%whole "key-hud-timeout"
                                             (pick 'key-hud-timeout key-hud-timeout)))
              (cons 'osd? (%boolean "osd?" (pick 'osd? osd?)))
              (cons 'osd-position (%checked "osd-position"
                                            (pick 'osd-position osd-position)
                                            %positions))
              (cons 'osd-size (%whole "osd-size" (pick 'osd-size osd-size)))
              (cons 'osd-timeout (%whole "osd-timeout"
                                         (pick 'osd-timeout osd-timeout)))
              (cons 'watch-brightness? (%boolean "watch-brightness?"
                                                 (pick 'watch-brightness?
                                                       watch-brightness?)))
              (cons 'watch-volume? (%boolean "watch-volume?"
                                             (pick 'watch-volume? watch-volume?)))
              (cons 'watch-media? (%boolean "watch-media?"
                                            (pick 'watch-media? watch-media?)))
              (cons 'media-player (%optional "media-player"
                                             (pick 'media-player media-player)))
              (cons 'input-devices (%paths "input-devices"
                                           (pick 'input-devices input-devices)))
              (cons 'capture-command (%optional "capture-command"
                                                (pick 'capture-command
                                                      capture-command)))
              (cons 'copy-command (%optional "copy-command"
                                             (pick 'copy-command copy-command)))))
  %settings)

;; The defaults, spelled once: a file that never calls `(auga-lens!)` gets exactly
;; what `(auga-lens!)` with no arguments gives.
(define (default-settings)
  (auga-lens!))

;; What the Rust reader asks for.
(define (auga-lens-settings)
  (or %settings (default-settings)))

;; Forget what the last file said.  The reader calls this before evaluating a
;; file, so a save that removes the `(auga-lens!)` call goes back to the defaults.
(define (auga-lens-reset!)
  (set! %settings #f)
  #f)
