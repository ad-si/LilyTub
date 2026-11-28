;;; Text: font selection, shaping and markup interpretation.  Only fonts
;;; shipped with LilyPond are used, and no character they lack.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))
(define (try thunk) (catch #t thunk (lambda (key . args) key)))
(define (basename-of s)
  (let ((i (string-rindex s #\/))) (if i (substring s (+ i 1)) s)))
;; File names depend on where the fonts are installed.
(define (clean x)
  (cond ((pair? x) (cons (clean (car x)) (clean (cdr x))))
        ((and (string? x) (string-index x #\/)) (basename-of x))
        (else x)))

;; A paper like the default one, at a staff size of 20 points.
(define paper (ly:make-output-def))
(define pscope (ly:output-def-scope paper))
(define pt (/ 25.4 72.27))
(module-define! pscope 'mm 1.0)
(module-define! pscope 'in 25.4)
(module-define! pscope 'pt pt)
(layout-set-absolute-staff-size-in-module pscope (* 20 pt))
(define fonts '((music . "emmentaler") (serif . "LilyPond Serif") (sans . "LilyPond Sans Serif") (typewriter . "LilyPond Monospace")))
(define replacements '(("(c)" . "©") ("--" . "–") ("---" . "—") ("..." . "…") ("ß" . "ss") ("a" . "A") ("" . "x") (sym . "y") ("--" . "ignored")))
(define defaults
  `((fonts . ,fonts) (baseline-skip . 3) (word-space . 0.6) (replacement-alist . ()) (string-transformers . (,ly:perform-text-replacements))))
(module-define! pscope 'property-defaults defaults)
(define base-props `((font-encoding . latin1) (font-size . 0) ,@defaults))
(define (props . more) (list more base-props))
(define (show-stencil s) (t (clean (ly:stencil-expr s)) (ly:stencil-extent s 0) (ly:stencil-extent s 1)))
(define (show m . more) (show-stencil (interpret-markup paper (apply props more) m)))
(define (extents m . more)
  (let ((s (interpret-markup paper (apply props more) m))) (t (ly:stencil-extent s 0) (ly:stencil-extent s 1))))

;; Plain strings: the stencil expression and the extents.
(show "Hello")
(show "")
(show " ")
(show "A  b")
(show "Hello" '(font-series . bold))
(show "Hello" '(font-shape . italic))
(show "Hello" '(font-series . bold) '(font-shape . italic))
(show "Hello" '(font-family . sans))
(show "Hello" '(font-family . typewriter))
(show "Hello" '(font-family . sans) '(font-series . bold) '(font-shape . italic))
(show "Hello" '(font-family . typewriter) '(font-shape . oblique))
(for-each (lambda (size) (show "Hxg" `(font-size . ,size))) '(-6 -3 -2.5 -1 1 2 3 6 12))
;; Kerning and ligatures.
(show "AV Tor Ty. ffi fl office")
(show "office affluent" '(font-features . ("-liga")))
(show "office" '(font-features . ("liga=0" "kern=0")))
(show "AVA" '(font-features . ("-kern")))
(show "1/2 fi" '(font-name . "TeX Gyre Schola") '(font-features . ("frac" "smcp")))
(t (try (lambda () (show "x" '(font-features . ("liga" 1))))) (try (lambda () (show "x" '(font-features . "liga")))))
;; Scripts: runs are split where the script changes.
(show "Привет, мир!")
(show "αβγ δ Ω")
(show "a©b Привет (мир) [x] «y»")
(show "Tor Tr. ¼ × ÷ 3×4 — “q”")
(show "naïve café Åse Ærø ß")
;; Other white space becomes a space.
(show "a\tb\nc")
;; Fonts by description.
(for-each (lambda (name) (show "Hey" `(font-name . ,name)))
          '("C059" "C059 Bold" "C059 Italic 12" "C059, Bold Italic" "TeX Gyre Schola" "TeX Gyre Schola Bold 12" "TeX Gyre Heros, Italic"
            "TeX Gyre Cursor Bold Italic" "Nimbus Sans" "Nimbus Mono PS Bold Italic 5" "nimbus sans bold" "NimbusSans" "LilyPond Serif Semi-Bold"
            "LilyPond Sans Serif Heavy Oblique" "C059 Light Condensed" "C059 weight=650" "C059 Regular Roman" "C059 Normal" "C059, 12" " C059 ,  TeX Gyre Schola , "
            "C059 Small-Caps" "C059 Ultra-Expanded Thin" "C059 12px" "C059 Demi-Bold Extra-Condensed"))
;; Font properties that select a description.
(for-each (lambda (series) (show "Hey" `(font-series . ,series)))
          '(thin ultralight extralight light semilight demilight book normal regular medium semibold demibold bold ultrabold extrabold heavy black ultraheavy ultrablack extrablack))
(for-each (lambda (shape) (show "Hey" `(font-shape . ,shape))) '(upright italic oblique slanted))
(for-each (lambda (stretch) (show "Hey" `(font-stretch . ,stretch)))
          '(ultra-condensed extra-condensed condensed semi-condensed normal semi-expanded expanded extra-expanded ultra-expanded))
(show "Hey" '(font-variant . normal))
;; Small capitals: emulated with capitals in C059, a font feature in TeX Gyre Schola.
(show "Hello World" '(font-variant . small-caps))
(show "éa Bß c" '(font-variant . small-caps))
(show "Hello World" '(font-variant . small-caps) '(font-family . sans) '(font-series . bold))
(show "Hello World" '(font-variant . small-caps) '(font-name . "TeX Gyre Schola"))
;; A character missing in the first family comes from the next.
(show "Việt ễ" '(font-name . "C059, TeX Gyre Schola"))
(show "ễ ễ x" '(font-name . "C059, TeX Gyre Schola"))
(show "x ễ" '(font-name . "C059, TeX Gyre Schola Bold"))
;; An upright face standing in for an italic one: its glyphs are measured
;; in another way, and a space gets odd extents.
(show "f 12" '(font-name . "Emmentaler-20 Italic"))
(show " " '(font-name . "Emmentaler-20 Oblique"))
;; Marks.
(show "é é x́ ạ̈" '(font-name . "TeX Gyre Schola"))
(show "é ñ" '(font-name . "TeX Gyre Heros"))
;; Text in the music font.
(show "fmprsz" '(font-encoding . fetaText))
(show "ff mp sfz 0123456789 +-.," '(font-encoding . fetaText))
(for-each (lambda (size) (show "f12" '(font-encoding . fetaText) `(font-size . ,size))) '(-6 -3 -1 1 2 3 4 6))
(show "f" '(font-encoding . fetaText) '(font-family . sans))
;; The fonts themselves.
(define (text-font . more) (ly:paper-get-font paper (apply props more)))
(define tf (text-font))
(t tf (ly:font-metric? tf) (ly:pango-font? tf) (ly:otf-font? tf) (eq? tf (text-font)) (eq? tf (text-font '(font-series . bold))))
(t (ly:font-name tf) (ly:font-file-name tf) (ly:font-magnification tf) (ly:font-design-size tf))
(t (ly:font-glyph-name-to-index tf "A") (ly:font-glyph-name-to-index tf "nonexistent") (ly:font-index-to-charcode tf 7) (ly:stencil-expr (ly:font-get-glyph tf "nonexistent")))
;; The order of the entries is that of a hash table.
(define (physical-fonts font) (clean (sort (ly:pango-font-physical-fonts font) (lambda (a b) (string<? (car a) (car b))))))
(t (physical-fonts tf) (ly:pango-font-physical-fonts 1))
(t (physical-fonts (text-font '(font-name . "C059, TeX Gyre Schola"))))
(t (length (ly:paper-fonts paper)) (ly:paper-outputscale paper))
;; Text replacements.
(define rprops (list `((replacement-alist . ,replacements))))
(define (replaced str) (let ((m (ly:perform-text-replacements #f rprops str))) (if (pair? m) (cadr m) m)))
(for-each (lambda (str) (t str (replaced str))) '("" "x" "(c) 2024" "1--2---3----4" "wait..." "....." "Straße" "(c)(c)" "aaa" "--" "é--é" "(c" "–"))
(t (ly:perform-text-replacements #f '() "a--b") (ly:perform-text-replacements #f (list '((replacement-alist . ()))) "a--b"))
(show "Straße (c) 1--2..." `(replacement-alist . ,replacements))
(show "Straße" `(string-transformers . (,(lambda (layout props str) (string-upcase str)) ,(lambda (layout props str) (string-append str "!")))))
;; Markups.
(show (markup #:bold "Hello"))
(show (markup #:italic #:fontsize 2 "Hello"))
(show (markup "Hello" #:bold "World"))
(show (markup #:line ("a" "b" #:italic "c")))
(show (markup #:concat ("a" #:bold "b" "c")))
(show (markup #:column ("ab" "cd")))
(show (markup #:sans "Hello" #:typewriter "World" #:serif "x"))
(show (markup #:fontCaps "Hello"))
(show (markup #:smallCaps "Hello"))
(show (markup #:dynamic "sfz" #:number "12" #:finger "3"))
(show (markup #:musicglyph "clefs.G" #:musicglyph "noteheads.s2"))
(show (markup #:super "x" #:sub "y" #:huge "A" #:tiny "B"))
(show (markup #:override '(font-name . "TeX Gyre Heros Bold") "Hello"))
(show (markup #:with-color "red" "red" #:box "box" #:underline "under"))
(extents (markup #:center-column ("Hello" #:bold "World!")))
(t (map (lambda (x) (try (lambda () (ly:text-interface::interpret-markup x (props) "x")))) (list 1 "paper"))
   (ly:stencil-expr (ly:text-interface::interpret-markup paper (props) "")))
