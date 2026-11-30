;;; Font fallback to system fonts for characters that the requested
;;; families lack: Fontconfig's stock configuration lists fonts for the
;;; generic families, for Latin (60-latin.conf) and then for other scripts
;;; (65-nonlatin.conf).  Depends on the fonts installed; the expectations
;;; were recorded on macOS, with an English locale (Pango's sample text
;;; for the width of characters no font has depends on it).

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))
(define (basename-of s)
  (let ((i (string-rindex s #\/))) (if i (substring s (+ i 1)) s)))
(define (clean x)
  (cond ((pair? x) (cons (clean (car x)) (clean (cdr x))))
        ((and (string? x) (string-index x #\/)) (basename-of x))
        (else x)))

(define paper (ly:make-output-def))
(define pscope (ly:output-def-scope paper))
(define pt (/ 25.4 72.27))
(module-define! pscope 'mm 1.0)
(module-define! pscope 'in 25.4)
(module-define! pscope 'pt pt)
(layout-set-absolute-staff-size-in-module pscope (* 20 pt))
(define (props family)
  `(((font-encoding . latin1) (font-size . 0)
     (fonts . ((music . "emmentaler") (serif . ,family) (sans . ,family) (typewriter . ,family)))
     (baseline-skip . 3) (word-space . 0.6) (replacement-alist . ()))))
(define (show family text)
  (let ((s (interpret-markup paper (props family) text)))
    (t family text (clean (ly:stencil-expr s)) (ly:stencil-extent s 0) (ly:stencil-extent s 1))))

(for-each
 (lambda (family)
   (for-each (lambda (text) (show family text))
             '("いろは" "漢字" "한글" "זה כיף" "à vo")))
 ;; Not monospace: 65-nonlatin.conf names no macOS font for it, and
 ;; Fontconfig's choice among the remaining fonts is not reproduced.
 '("No Such Font, serif" "No Such Font, sans-serif"))
;; Cyrillic falls back on Times New Roman, which kerns with the legacy
;; 'kern' table: HarfBuzz splits the scaled value of a pair.
(show "No Such Font, serif" "Привет, Тиль")

;; Families that Fontconfig's stock configuration gives a generic family:
;; well-known ones (45-latin.conf) and by their names (48-guessfamily.conf).
(for-each (lambda (family) (show family "Title AV"))
          '("DejaVu Sans Mono" "Bitstream Vera Sans" "Linux Libertine O" "Some Mono" "Some Sans" "Some Serif"))
(define (show-markup family label m)
  (let ((s (interpret-markup paper (props family) m)))
    (t family label (clean (ly:stencil-expr s)) (ly:stencil-extent s 0) (ly:stencil-extent s 1))))
(show-markup "Times New Roman" "bold" (make-bold-markup "Title To."))

;; A character the music font lacks takes the average width of the
;; English sample text, set with fallback among LilyPond's own fonts only
;; (the configuration for Emmentaler has no substitution rules, and the
;; newest version of the equally good fonts wins).
(ly:set-option 'warning-as-error #t)
(for-each (lambda (size)
            ;; Measuring and drawing warn once each.
            (ly:expect-warning "no glyph for character 'i' (U+0069 LATIN SMALL LETTER I) in font")
            (ly:expect-warning "no glyph for character 'i' (U+0069 LATIN SMALL LETTER I) in font")
            (show-markup "No Such Font" size (make-fontsize-markup size (make-number-markup "1i+inf.0"))))
          '(0 3 -3))
(ly:set-option 'warning-as-error #f)

;; Fontconfig 2.18 ranks fonts that have the generic family of the request
;; (48-guessfamily.conf) above those that cover the language: ℣ comes from
;; STIX Two Text, a serif font by Fontconfig's lists, not from STIX Two
;; Math, a math font.  The default instance of a variable font (STIX Two
;; Text is one) is not rejected with the font.
(for-each (lambda (family) (show family "℣. a"))
          '("No Such Font, serif" "No Such Font, sans-serif"))

;; The same for a system font whose names (Cochin's) are only in the
;; Macintosh encoding, set with font-name: Pango lays the sample text out
;; in the family that Fontconfig names the font by.
(for-each (lambda (font)
            (define (in-font m) (make-override-markup (cons 'font-name font) m))
            (ly:expect-warning "no glyph for character '♯' (U+266F MUSIC SHARP SIGN) in font")
            (show-markup font "number" (in-font (make-number-markup "1♯")))
            (ly:expect-warning "no glyph for character '♯' (U+266F MUSIC SHARP SIGN) in font")
            (show-markup font "fontsize -5 number" (in-font (make-fontsize-markup -5 (make-number-markup "♯")))))
          '("Cochin Bold" "Cochin"))

;; Metric-compatible families stand in for each other (30-metric-aliases.conf),
;; through a family that names them all: Century Schoolbook L, which macOS
;; lacks, is set in LilyPond's TeX Gyre Schola, Liberation Serif in Times
;; New Roman, Arimo in Arial.  Nimbus Sans Narrow has no installed stand-in
;; and falls back on sans-serif.
(for-each (lambda (family) (show family "Title AV"))
          '("Century Schoolbook L" "C059" "Liberation Serif" "Nimbus Sans Narrow" "Arimo"))
