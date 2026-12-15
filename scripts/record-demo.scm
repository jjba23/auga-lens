#!/usr/bin/env guile
!#
;; auga-lens -- record the demo GIF the README opens with
;;
;; SPDX-License-Identifier: MIT
;; Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>
;;
;;   scripts/record-demo.scm [OUTPUT] [--keep]
;;
;; Records the demo from the program itself in a live Wayland session: a flat
;; slide is shown fullscreen (mpv) as the backdrop, AugaLens is asked for each of
;; its faces in turn, and a still is taken of every stage with grim.  The
;; stills are assembled into one GIF with ImageMagick.
;;
;; A live session is what this needs, because the demo is about where the
;; overlays land: the volume card at the bottom centre, the key HUD at the
;; bottom right, the lens and the picker around the pointer.  A headless cage
;; session does not place layer surfaces by their anchors and would show them
;; all at the top left.
;;
;; Nothing here touches your settings: the configuration, the recorded key
;; stream and the frames live in a temporary directory that is removed when
;; the recording is done (--keep leaves it behind).  The recording runs on a
;; session bus of its own through dbus-run-session where that is installed, so
;; it never talks to an AugaLens daemon you may already be running.
;;
;; Needs: a live Wayland session (WAYLAND_DISPLAY), guile 3.0, mpv, grim,
;; ImageMagick (magick), wtype, and target/debug/auga-lens built (cargo build).
;;
;; The recording is frame-driven and made of stills: every stage waits for the
;; pixels it expects -- an overlay dimming the screen, a card appearing, the
;; key pills showing -- before the still is taken, so the GIF comes out the
;; same on a fast machine and a slow one.  Each stage is one or more stills
;; with a delay of its own, so the file is small and the timing exact.

(use-modules (ice-9 binary-ports)
             (ice-9 popen)
             (ice-9 rdelim)
             (rnrs bytevectors)
             (srfi srfi-1)
             (srfi srfi-11)
             (srfi srfi-13))

;; ---------------------------------------------------------------------------
;; Talking to the session
;; ---------------------------------------------------------------------------

(define script (car (command-line)))
(define args (cdr (command-line)))
(define root
  (dirname (dirname (if (string-prefix? "/" script)
                        script
                        (string-append (getcwd) "/" script)))))

(define (say fmt . rest)
  (apply format #t (string-append "record-demo: " fmt "\n") rest)
  (force-output))

(define (shell-quote word)
  (string-append "'" (string-join (string-split word #\') "'\\''") "'"))

(define (command-string command)
  (string-join (map shell-quote command) " "))

;; Run COMMAND and answer its status (0 is success).
(define (run . command)
  (apply system* command))

(define (must-run what . command)
  (let ((status (apply system* command)))
    (unless (zero? status)
      (error (format #f "~a failed (~a): ~a" what status (command-string command))))))

;; Run COMMAND in the background, its output in LOG, and answer its pid.  The
;; shell only launches it: exec makes the pid the program's own.
(define pids '())

(define (spawn! log . command)
  (let* ((line (let* ((port (open-pipe* OPEN_READ "sh" "-c"
                                         (string-append "exec " (command-string command)
                                                        " >" (shell-quote log) " 2>&1 & echo $!")))
                      (line (read-line port)))
                 (close-pipe port)
                 line))
         (pid (and line (string->number (string-trim-both line)))))
    (unless pid
      (error (format #f "could not start ~a" (command-string command))))
    (set! pids (cons pid pids))
    pid))

(define (alive? pid)
  (zero? (system* "sh" "-c" (format #f "kill -0 ~a 2>/dev/null" pid))))

(define (stop! pid)
  (when pid
    (system* "sh" "-c" (format #f "kill ~a 2>/dev/null || true" pid))
    (set! pids (delete pid pids))))

(define (stop-all!)
  (for-each (lambda (pid)
              (system* "sh" "-c" (format #f "kill ~a 2>/dev/null || true" pid)))
            pids)
  (set! pids '()))

(define (wait-gone pid tries)
  (let loop ((left tries))
    (cond ((not (alive? pid)) #t)
          ((<= left 0) #f)
          (else (usleep 100000) (loop (- left 1))))))

;; ---------------------------------------------------------------------------
;; Reading pixels
;; ---------------------------------------------------------------------------

;; The hex colour (six digits, RGB; a capture with an alpha channel answers
;; eight, and the alpha is not part of what is looked at) of one pixel of
;; IMAGE, or #f when it cannot be read.
(define (pixel image x y)
  (catch #t
    (lambda ()
      (let* ((port (open-pipe* OPEN_READ "magick" image "-format"
                               (format #f "%[hex:p{~a,~a}]" x y) "info:"))
             (line (read-line port)))
        (close-pipe port)
        (let ((hex (and line (string-trim-both line))))
          (and hex (>= (string-length hex) 6) (substring hex 0 6)))))
    (lambda _ #f)))

(define (image-size image)
  (let* ((port (open-pipe* OPEN_READ "magick" "identify" "-format" "%w %h" image))
         (line (read-line port)))
    (close-pipe port)
    (let ((parts (string-split (string-trim-both line) #\space)))
      (cons (string->number (car parts)) (string->number (cadr parts))))))

;; Screenshot the session into FILE at half size (one frame of the GIF).
(define (screenshot file)
  (must-run "grim" "grim" "-s" "0.5" file)
  file)

(define (sample file points)
  (map (lambda (point)
         (cons point (pixel file (car point) (cdr point))))
       points))

;; Wait until any of POINTS has a different colour than it had in OLD, and
;; answer the screenshot that showed it.
(define (wait-change probe points old tries)
  (let loop ((left tries))
    (screenshot probe)
    (let ((now (sample probe points)))
      (cond ((not (equal? now old)) now)
            ((<= left 0) #f)
            (else (usleep 150000) (loop (- left 1)))))))

;; Wait until the backdrop is on screen: its flat left-middle is the one
;; colour nothing else in a session has.
(define (wait-backdrop probe tries)
  (let loop ((left tries))
    (screenshot probe)
    (let ((size (image-size probe)))
      (if (and (pair? size)
               (>= (car size) 100)
               (equal? (pixel probe 8 (quotient (cdr size) 2)) "101722"))
          size
          (if (<= left 0)
              #f
              (begin (usleep 200000) (loop (- left 1))))))))

;; ---------------------------------------------------------------------------
;; The frames
;; ---------------------------------------------------------------------------

(define work #f)
(define frames '())     ; ((file . delay-in-centiseconds) ...) in order

(define probe #f)
(define scaled-size #f) ; (width . height) of the half-size screenshots

(define (take-still! name delay)
  (let* ((file (format #f "~a/still-~a-~a.png" work (length frames) name)))
    (screenshot file)
    (set! frames (append frames (list (cons file delay))))
    (say "still ~a (~a)" (length frames) name)
    file))

;; Where an overlay's presence is looked for: the four corners (where the lens,
;; the picker and the zoom dim or replace the backdrop) and the quarters and
;; centre (where a zoom moves what was there).  One point can land on a colour
;; the overlay keeps; a spread of them does not.
(define (probe-points)
  (let* ((w (car scaled-size))
         (h (cdr scaled-size))
         (left 4)
         (right (- w 5))
         (top 4)
         (bottom (- h 5))
         (xs (list left (quotient w 4) (quotient w 2) (quotient (* w 3) 4) right))
         (ys (list top (quotient h 4) (quotient h 2) (quotient (* h 3) 4) bottom)))
    (append-map (lambda (y)
                  (map (lambda (x) (cons x y)) xs))
                ys)))

;; One point inside the volume card when it sits at the bottom centre.
(define (osd-point)
  (cons (quotient (car scaled-size) 2) (- (cdr scaled-size) 30)))

;; One point inside the key HUD when it sits at the bottom right.
(define (key-hud-point)
  (cons (- (car scaled-size) 45) (- (cdr scaled-size) 22)))

;; Open an interactive overlay, take one still per key press, and close it.
;; KEYS is a list of (wtype-args . still-name) after the opening still.
;; One still when the overlay opens, then one still per step (a wtype key press
;; and the still that follows it), then Escape closes it.
(define (record-overlay! name auga-lens-arguments opening-delay steps)
  (say "stage ~a" name)
  (screenshot probe)
  (let* ((before (sample probe (probe-points)))
         (pid (apply spawn! (format #f "~a/overlay.log" work)
                     (string-append root "/target/debug/auga-lens")
                     "--config" (format #f "~a/settings.scm" work)
                     auga-lens-arguments)))
    (unless (wait-change probe (probe-points) before 50)
      (error (format #f "the ~a did not appear" name)))
    (usleep 150000)
    (take-still! name opening-delay)
    (for-each (lambda (step)
                (apply must-run "wtype" "wtype" (car step))
                (usleep 300000)
                (take-still! (cadr step) (caddr step)))
              steps)
    (must-run "wtype" "wtype" "-k" "Escape")
    (unless (wait-gone pid 40)
      (error (format #f "the ~a did not close on Escape" name)))))

(define (record-osd! name kind level delay)
  (say "stage osd ~a" name)
  (screenshot probe)
  (let* ((point (osd-point))
         (before (sample probe (list point)))
         (pid (spawn! (format #f "~a/overlay.log" work)
                      (string-append root "/target/debug/auga-lens")
                      "--config" (format #f "~a/settings.scm" work)
                      "--osd" kind level)))
    (unless (wait-change probe (list point) before 50)
      (error "the OSD card did not appear"))
    (usleep 120000)
    (take-still! name delay)
    ;; The card takes itself away, and the one-shot process leaves with it.
    (unless (wait-gone pid 60)
      (error "the OSD card did not time out"))
    (usleep 200000)))

(define (record-key-hud! delay)
  (say "stage key HUD")
  (screenshot probe)
  (let* ((point (key-hud-point))
         (before (sample probe (list point)))
         (pid (spawn! (format #f "~a/daemon.log" work)
                      (string-append root "/target/debug/auga-lens")
                      "--config" (format #f "~a/settings.scm" work))))
    (unless (wait-change probe (list point) before 60)
      (error "the key HUD did not appear"))
    (usleep 150000)
    (take-still! "key-hud" delay)
    (system* "sh" "-c"
             (format #f "~a --config ~a --quit >/dev/null 2>&1 || true"
                     (shell-quote (string-append root "/target/debug/auga-lens"))
                     (shell-quote (format #f "~a/settings.scm" work))))
    (wait-gone pid 40)))

;; ---------------------------------------------------------------------------
;; The files the recording needs
;; ---------------------------------------------------------------------------

(define backdrop-colour "#101722")
(define backdrop-band "#141c2b")

(define (write-backdrop file)
  (apply must-run "the backdrop"
         "magick" "-size" "1920x1080" (string-append "xc:" backdrop-colour)
         (append
          (list "-fill" backdrop-band "-draw" "rectangle 0,0 1919,139"
                "-fill" "#1a2333" "-draw" "rectangle 360,260 1560,760"
                "-font" "DejaVu-Sans-Bold" "-pointsize" "200"
                "-fill" "#eef1f8" "-gravity" "center"
                "-annotate" "+0-40" "AugaLens"
                "-font" "DejaVu-Sans" "-pointsize" "40"
                "-fill" "#aab3c5" "-annotate" "+0+170"
                "a lens, a zoom, a colour picker, a key HUD and a volume card"
                "-gravity" "NorthWest")
          ;; A row of colour swatches for the picker and the lens to find.
          (append-map
           (lambda (swatch)
             (list "-fill" (car swatch)
                   "-draw" (format #f "rectangle ~a,840 ~a,950"
                                   (cadr swatch) (+ (cadr swatch) 130))))
           '(("#ffd166" 480) ("#ef476f" 640) ("#06d6a0" 800)
             ("#118ab2" 960) ("#7aa2f7" 1120) ("#f2f0eb" 1280)))
          (list file))))

(define (write-settings file keys-device)
  (call-with-output-file file
    (lambda (port)
      (format port "(use-modules (auga-lens config))\n\n")
      (format port "(auga-lens!\n")
      (format port " #:foreground \"#f2f0eb\"\n")
      (format port " #:background \"#141a26\"\n")
      (format port " #:accent \"#7aa2f7\"\n")
      (format port " #:border-color \"rgba(255, 255, 255, 0.30)\"\n")
      (format port " #:border-width 1\n")
      (format port " #:radius 24\n")
      (format port " #:opacity 0.78\n")
      (format port " #:material 'glass\n")
      (format port " #:shadow? #t\n")
      (format port " #:font \"DejaVu Sans\"\n")
      (format port " #:font-size \"11pt\"\n")
      (format port " #:osd-position 'bottom-center\n")
      (format port " #:osd-size 260\n")
      (format port " #:osd-timeout 1400\n")
      (format port " #:key-hud? #t\n")
      (format port " #:key-hud-position 'bottom-right\n")
      (format port " #:key-hud-size 30\n")
      (format port " #:key-hud-timeout 1200\n")
      (format port " #:watch-brightness? #f\n")
      (format port " #:watch-volume? #f\n")
      (format port " #:lens-size 260\n")
      (format port " #:lens-zoom 3\n")
      (format port " #:lens-dim 0.35\n")
      (format port " #:lens-crosshair? #t\n")
      (format port " #:zoom-factor 2\n")
      (format port " #:zoom-step 0.5\n")
      (format port " #:picker-zoom 12\n")
      (format port " #:picker-grid? #t\n")
      (format port " #:picker-format 'hex\n")
      (format port " #:input-devices \"~a\")\n" keys-device))))

;; The key events the key HUD shows: Ctrl, Shift and A held down, written as
;; the `struct input_event' records a 64-bit kernel produces (16 bytes of
;; timeval, then EV_KEY, the code and the value).
(define (write-events file)
  (let ((port (open-file file "wb")))
    (for-each
     (lambda (event)
       (let ((code (car event))
             (value (cdr event)))
         (put-bytevector port (make-bytevector 16 0))
         (put-bytevector port (u8-list->bytevector (list 1 0)))
         (put-bytevector port (u8-list->bytevector
                               (list (logand code 255) (logand (ash code -8) 255))))
         (put-bytevector port (u8-list->bytevector
                               (list (logand value 255)
                                     (logand (ash value -8) 255)
                                     (logand (ash value -16) 255)
                                     (logand (ash value -24) 255))))))
     '((29 . 1)    ; KEY_LEFTCTRL
       (42 . 1)    ; KEY_LEFTSHIFT
       (30 . 1)))  ; KEY_A
    (close-port port)))

;; ---------------------------------------------------------------------------
;; The GIF
;; ---------------------------------------------------------------------------

(define (write-gif output)
  (when (file-exists? output)
    (delete-file output))
  (apply must-run "the GIF"
         "magick" "-loop" "0"
         (append
          (append-map (lambda (frame)
                        (list "-delay" (number->string (cdr frame)) (car frame)))
                      frames)
          (list "-resize" "900x" "-colors" "64" "-layers" "Optimize" output)))
  (say "wrote ~a (~a frames)" output (length frames)))

;; ---------------------------------------------------------------------------
;; The recording
;; ---------------------------------------------------------------------------

(define (parse-args arguments)
  (let loop ((left arguments) (output #f) (keep #f))
    (cond ((null? left) (values (or output (string-append root "/assets/auga-lens-demo.gif"))
                                keep))
          ((member (car left) '("-h" "--help"))
           (display "Usage: scripts/record-demo.scm [OUTPUT] [--keep]\n")
           (exit 0))
          ((string=? (car left) "--keep")
           (loop (cdr left) output #t))
          (else (loop (cdr left) (car left) keep)))))

(define (require-tools!)
  (for-each
   (lambda (tool)
     (unless (zero? (system* "sh" "-c" (format #f "command -v ~a >/dev/null 2>&1" tool)))
       (error (format #f "~a is missing" tool))))
   '("mpv" "grim" "magick" "wtype"))
  (unless (getenv "WAYLAND_DISPLAY")
    (error "no Wayland session to record (WAYLAND_DISPLAY is not set)"))
  (unless (file-exists? (string-append root "/target/debug/auga-lens"))
    (error "target/debug/auga-lens is missing; run `cargo build' first")))

(define (make-work-dir)
  (let* ((port (open-pipe* OPEN_READ "mktemp" "-d" "/tmp/auga-lens-demo-XXXXXX"))
         (line (read-line port)))
    (close-pipe port)
    (string-trim-both line)))

(define (record! output keep?)
  (require-tools!)
  (set! work (make-work-dir))
  (set! probe (string-append work "/probe.png"))
  (say "work directory ~a" work)

  ;; The recording gets its own config directories and its own copy of the
  ;; Scheme module, so the session's own settings cannot leak into the frames.
  (setenv "XDG_CONFIG_HOME" (string-append work "/config"))
  (setenv "XDG_CACHE_HOME" (string-append work "/cache"))
  (setenv "XDG_DATA_HOME" (string-append work "/data"))
  (setenv "AUGA_LENS_SCHEME_DIR" (string-append root "/scheme"))
  (must-run "mkdir" "mkdir" "-p"
            (string-append work "/config")
            (string-append work "/cache")
            (string-append work "/data"))

  (write-backdrop (string-append work "/backdrop.png"))
  (write-events (string-append work "/keys.events"))
  (write-settings (string-append work "/settings.scm")
                  (string-append work "/keys.events"))

  (dynamic-wind
    (lambda () #t)
    (lambda ()
      ;; 1. The backdrop, fullscreen on the output as it is.
      (spawn! (string-append work "/mpv.log")
              "mpv" "--really-quiet" "--no-config" "--fs" "--panscan=1.0"
              "--loop=inf" "--no-audio" "--no-osc" "--no-input-default-bindings"
              "--no-border" (string-append work "/backdrop.png"))
      (let ((size (wait-backdrop probe 60)))
        (unless size (error "the backdrop did not appear"))
        (set! scaled-size size)
        (say "backdrop on a ~ax~a screen (half size)" (car size) (cdr size)))
      (usleep 300000)
      (take-still! "backdrop" 70)

      ;; 2. The lens: it opens at 3x, then a minus press makes it 2.4x.
      (record-overlay! "lens" (list "--lens") 90
                       '((("-k" "minus") "lens-zoom" 90)))

      ;; 3. The full-screen zoom: 2x, then a step of the configured 0.5.
      (record-overlay! "zoom" (list "--zoom" "2") 80
                       '((("-k" "plus") "zoom-2.5x" 80)
                         (("-k" "plus") "zoom-3x" 80)))

      ;; 4. The colour picker: the grid on, then g turns it off.
      (record-overlay! "picker" (list "--pick") 90
                       '((("g") "picker-nogrid" 90)))

      ;; 5. The volume card at the bottom centre, then the brightness card.
      (record-osd! "volume" "volume" "40" 90)
      (record-osd! "brightness" "brightness" "70" 90)

      ;; 6. The key HUD at the bottom right, from the recorded key stream.
      (record-key-hud! 120)

      ;; The GIF is assembled before the frames are cleaned up.
      (write-gif output))
    (lambda ()
      (stop-all!)
      (if keep?
          (say "kept ~a" work)
          (begin
            (system* "rm" "-rf" work)
            (set! work #f))))))

(define (main)
  (let-values (((output keep?) (parse-args args)))
    ;; A session of our own: an AugaLens daemon started by the recording must not
    ;; be forwarded to one the session may already be running.
    (when (and (not (getenv "AUGA_LENS_RECORD_SESSION"))
               (zero? (system* "sh" "-c" "command -v dbus-run-session >/dev/null 2>&1")))
      (setenv "AUGA_LENS_RECORD_SESSION" "1")
      (let ((status (apply system* "dbus-run-session" "--"
                           "guile" "--no-auto-compile"
                           script (if keep? (list output "--keep") (list output)))))
        (exit (if (and (integer? status) (zero? status)) 0 1))))
    (exit
     (catch #t
       (lambda ()
         (record! output keep?)
         0)
       (lambda (key . rest)
         (format (current-error-port) "record-demo: ~a: ~a\n" key rest)
         1)))))

(main)
