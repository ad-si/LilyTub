;;; The stencils that come from the music font: lily/note-head.cc, lily/rest.cc,
;;; lily/flag.cc, and the shortening of ledger lines next to accidentals in
;;; lily/ledger-line-spanner.cc.  Every grob has its `font` property set, so
;;; that Font_interface::get_default_font has nothing to select.
;;; See grobs.scm for how the grobs are made and how diagnostics are compared.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        ((ly:font-metric? x) 'font)
        (else x)))

(define (try thunk) (catch #t thunk (lambda (key . args) (list key args))))

;; Runs (body make-grob layout).
(define (with-grob-factory body)
  (define (prepare layout)
    (ly:output-def-set-variable! layout 'line-thickness 0.1)
    (ly:output-def-set-variable! layout 'staff-space 1.0)
    (ly:output-def-set-variable! layout 'blot-diameter 0.04)
    layout)
  (if (defined? 'lilypot:make-grob)
      (let ((layout (prepare (ly:make-output-def))))
        (body (lambda (name) (lilypot:make-grob name layout)) layout))
      (let* ((done #f)
             (layout (prepare (ly:output-def-clone $defaultlayout)))
             (eng (lambda (context)
                    (make-engraver
                     ((process-music engraver)
                      (if (not done)
                          (begin
                            (set! done #t)
                            (body (lambda (name) (ly:engraver-make-grob engraver name '())) layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

(define (glyph-tests make-grob layout)
  (define made '())
  (define font (ly:system-font-load "emmentaler-20"))
  (define (make name . props)
    (let ((g (make-grob name)))
      (set! made (cons g made))
      (ly:grob-set-property! g 'font font)
      (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
      g))
  (define group (make 'VerticalAxisGroup))
  (define staff
    (let ((st (make 'StaffSymbol)))
      (ly:grob-set-parent! st 1 group)
      st))
  (define (on-staff g)
    (ly:grob-set-object! g 'staff-symbol staff)
    (ly:grob-set-parent! g 1 group)
    g)
  (define (show s)
    (if (ly:stencil? s) (list (rounded (ly:stencil-expr s)) (rounded (ly:stencil-extent s 0)) (rounded (ly:stencil-extent s 1))) s))
  (define (stem dir . props)
    (apply make 'Stem (cons 'direction dir) props))
  (define (head dir . props)
    (let ((h (on-staff (apply make 'NoteHead props))))
      (ly:grob-set-object! h 'stem (stem dir))
      h))

  (ly:set-option 'warning-as-error #t)

  ;; ---- note heads ----
  (for-each
   (lambda (log)
     (let ((h (head UP (cons 'duration-log log) '(staff-position . 0))))
       (t 'head log (show (ly:note-head::print h)) (rounded (ly:note-head::calc-stem-attachment h)))))
   '(-1 0 1 2 3 7))
  (for-each
   (lambda (style)
     (for-each
      (lambda (log)
        (for-each
         (lambda (dir)
           (let ((h (head dir (cons 'duration-log log) (cons 'style style) '(staff-position . 1))))
             (t style log dir (ly:grob-property h 'glyph-name) (show (ly:grob-property h 'stencil))
                (rounded (ly:grob-property h 'stem-attachment)) (rounded (ly:grob-extent h h 0)))))
         (list UP DOWN)))
      '(0 1 2)))
   '(default altdefault cross harmonic harmonic-black harmonic-mixed diamond triangle slash xcircle do re mi fa la ti doThin
             faFunk sol mensural neomensural petrucci baroque semipetrucci blackpetrucci))
  ;; ancient styles have other glyphs for notes that are not on a line
  (for-each
   (lambda (style)
     (t style
        (map (lambda (spec)
               (let ((h (head UP (cons 'duration-log (car spec)) (cons 'style style) (cons 'staff-position (cadr spec)))))
                 (list (car (show (ly:note-head::print h))) (rounded (ly:note-head::calc-stem-attachment h)))))
             '((-1 0) (-1 1) (-2 4) (-2 5) (-3 -1) (-3 -2) (0 7) (0 8) (2 0) (2 1) (2 2.5)))))
   '(mensural neomensural petrucci baroque))
  (t 'kievan
     (map (lambda (spec)
            (let ((h (head (caddr spec) (cons 'duration-log (car spec)) '(style . kievan) (cons 'staff-position (cadr spec)))))
              (list (ly:grob-property h 'glyph-name) (car (show (ly:note-head::print h))) (rounded (ly:note-head::calc-stem-attachment h)))))
          `((-2 0 ,UP) (-1 0 ,UP) (-1 1 ,UP) (0 7 ,UP) (0 8 ,UP) (1 0 ,UP) (1 1 ,UP) (1 1 ,DOWN) (2 0 ,UP) (2 1 ,DOWN) (3 0 ,UP) (3 1 ,DOWN))))
  ;; kievan eighths look different under a beam
  (let ((plain (head UP '(duration-log . 3) '(style . kievan) '(staff-position . 0)))
        (beamed (head UP '(duration-log . 3) '(style . kievan) '(staff-position . 0)))
        (beam (make 'Beam)))
    (ly:grob-set-object! (ly:grob-object beamed 'stem) 'beam beam)
    (t (show (ly:note-head::print plain)) (show (ly:note-head::print beamed))))
  ;; a head whose stem has no direction, heads without a glyph
  (let ((h (head CENTER '(duration-log . 2) '(staff-position . 0))) (do (head CENTER '(duration-log . 2) '(style . fa) '(direction . ()))))
    (t (show (ly:note-head::print h)) (rounded (ly:note-head::calc-stem-attachment h)))
    (ly:expect-warning "direction of grob NoteHead must be UP or DOWN; using UP")
    (t (show (ly:note-head::print do)) (ly:grob-property do 'direction)))
  (let ((odd (head UP '(duration-log . 2) '(style . nonexistent) '(glyph-name . "2nonexistent"))))
    (ly:expect-warning "none of note heads `noteheads.s' or `noteheads.u' found")
    (t (show (ly:note-head::print odd)))
    (ly:expect-warning "none of note heads `noteheads.s' or `noteheads.u' found")
    (t (rounded (ly:note-head::calc-stem-attachment odd))))
  (let ((unnamed (head DOWN '(duration-log . 2) '(style . cross) '(glyph-name . #f))))
    (ly:expect-warning "none of note heads `noteheads.s' or `noteheads.d' found")
    (t (show (ly:note-head::print unnamed))))
  (t (try (lambda () (ly:note-head::print 1))) (try (lambda () (ly:note-head::calc-stem-attachment 1))))

  ;; ---- rests ----
  (let ()
    (define (rest log . props) (on-staff (apply make 'Rest (cons 'duration-log log) props)))
    (for-each
     (lambda (log)
       (let ((r (rest log)))
         (t 'rest log (show (ly:rest::print r)) (rounded (ly:rest::width r)) (rounded (ly:rest::height r))
            (rounded (ly:rest::pure-height r 0 1000)))))
     '(-3 -2 -1 0 1 2 3 4 5 6 7 8 9 10))
    (for-each
     (lambda (style)
       (t style (map (lambda (log) (car (show (ly:rest::print (rest log (cons 'style style)))))) '(-3 -2 -1 0 1 2 3 4 5 6 7))))
     '(default classical z mensural neomensural))
    ;; rests outside the staff get a ledger line, but their width ignores it
    (for-each
     (lambda (log)
       (t 'ledgered log
          (map (lambda (pos)
                 (let ((r (rest log (cons 'staff-position pos))))
                   (list (car (show (ly:rest::print r))) (equal? (ly:rest::width r) (ly:stencil-extent (ly:rest::print r) 0))
                         (rounded (ly:rest::height r)) (rounded (ly:rest::pure-height r 0 1000)))))
               '(-8 -6 -5 -4 -2 0 2 4 5 6 8 8.5))))
     '(-2 -1 0 1 2))
    (t (map (lambda (style) (car (show (ly:rest::print (rest 0 '(staff-position . 8) (cons 'style style)))))) '(mensural neomensural classical)))
    (t (show (ly:rest::print (rest -1 '(font-size . 3)))) (show (ly:rest::print (rest -1 '(font-size . -6))))
       (show (ly:rest::print (rest 1 '(font-size . 3)))))
    (let ((unset (on-staff (make 'Rest '(duration-log . ())))) (lone (make 'Rest '(duration-log . 0))))
      (t (show (ly:rest::print unset)) (ly:rest::width unset) (ly:rest::height unset) (show (ly:rest::print lone))))
    (ly:expect-warning "rest `rests.11' not found")
    (t (show (ly:rest::print (rest 11))))
    (ly:expect-warning "rest `rests.2nonexistent' not found")
    (t (show (ly:rest::print (rest 2 '(style . nonexistent)))))
    (t (try (lambda () (ly:rest::pure-height 1 0 0)))))

  ;; ---- flags ----
  (let ()
    (define (flag dir log . props)
      (let ((s (stem dir (cons 'duration-log log) '(X-extent . (-0.065 . 0.065)) '(Y-extent . (0 . 3.5))))
            (f (apply make 'Flag props)))
        (ly:grob-set-object! s 'staff-symbol staff)
        (ly:grob-set-parent! s 1 group)
        (ly:grob-set-parent! f 0 s)
        (ly:grob-set-parent! f 1 s)
        (ly:grob-set-object! s 'flag f)
        f))
    (for-each
     (lambda (dir)
       (for-each
        (lambda (log)
          (let ((f (flag dir log)))
            (t 'flag dir log (ly:grob-property f 'glyph-name) (show (ly:flag::print f)) (rounded (ly:flag::width f)))))
        '(3 4 5 6 7 8 9 10)))
     (list UP DOWN))
    (for-each
     (lambda (props)
       (t props (map (lambda (dir) (let ((f (apply flag dir 3 props))) (list (ly:grob-property f 'glyph-name) (car (show (ly:flag::print f))))))
                     (list UP DOWN))))
     '(((style . mensural)) ((style . stacked)) ((style . no-flag)) ((stroke-style . "grace")) ((stroke-style . ""))
       ((style . mensural) (stroke-style . "grace")) ((glyph-name . "flags.u5")) ((glyph-name . "noteheads.s2") (stroke-style . "grace"))))
    (ly:expect-warning "flag `flags.u11' not found")
    (t (show (ly:flag::print (flag UP 11))))
    (ly:expect-warning "flag `' not found")
    (t (show (ly:flag::print (flag UP 3 '(glyph-name . #f)))))
    (ly:expect-warning "flag stroke `uslash' not found")
    (t (show (ly:flag::print (flag UP 3 '(stroke-style . "slash")))))
    (ly:expect-warning "flag stroke `dslash' not found")
    (t (show (ly:flag::print (flag DOWN 3 '(style . stacked) '(stroke-style . "slash"))))))

  ;; ---- ledger lines next to accidentals ----
  (let* ((system (make 'NoteColumn '(X-extent . #f)))
         (paper-column (make 'PaperColumn)))
    (define (ledgers label pos glyph . props)
      (let* ((spanner (make 'LedgerLineSpanner)) (column (make 'NoteColumn '(X-extent . #f)))
             (accidental (apply make 'Accidental '(X-extent . (-1.0 . -0.2)) (cons 'glyph-name glyph) props))
             (h (make 'NoteHead (cons 'staff-position pos) '(X-offset . 0) (cons 'stencil (ly:font-get-glyph font "noteheads.s2")))))
        (ly:grob-set-parent! column 0 paper-column)
        (ly:grob-set-parent! spanner 0 system)
        (ly:grob-set-object! spanner 'staff-symbol staff)
        (ly:grob-set-parent! h 0 column)
        (on-staff h)
        (ly:grob-set-parent! accidental 0 h)
        (ly:grob-set-object! h 'accidental-grob accidental)
        (ly:pointer-group-interface::add-grob spanner 'note-heads h)
        (t label pos glyph (show (ly:ledger-line-spanner::print spanner)))))
    (ly:grob-set-parent! paper-column 0 system)
    (for-each
     (lambda (glyph)
       (for-each (lambda (pos) (ledgers 'accidental pos glyph)) '(6 7 8 9 -6 -7 -10)))
     '("accidentals.sharp" "accidentals.flat" "accidentals.natural" "accidentals.doublesharp" "accidentals.flatflat" "nonexistent"))
    (ledgers 'parenthesized 8 "accidentals.sharp" '(parenthesized . #t))
    (ledgers 'parenthesized -7 "accidentals.flat" '(parenthesized . #t))
    (ledgers 'far 8 "accidentals.flat" '(X-extent . (-3.0 . -2.0)))
    (ledgers 'empty 8 "accidentals.flat" '(X-extent . #f)))

  (for-each ly:grob-suicide! made)
  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory glyph-tests)
