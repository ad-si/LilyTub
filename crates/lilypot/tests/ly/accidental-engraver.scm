;;; Accidental_engraver: the bookkeeping of localAlterations and the
;;; evaluation of the accidental rules, for notes that need no accidental.
;;; Making an accidental ends in layout code
;;; (Accidental_placement::add_accidental,
;;; Side_position_interface::add_support), ties are asked for their heads
;;; (Tie::head).

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))
(ly:set-option 'warning-as-error #t)

(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (sim . ms) (make-music 'SimultaneousMusic 'elements ms))
(define (chord . ms) (make-music 'EventChord 'elements ms))
(define (note octave step log . props)
  (apply make-music 'NoteEvent 'duration (ly:make-duration log) 'pitch (ly:make-pitch octave step) props))
(define (altered octave step alteration log . props)
  (apply make-music 'NoteEvent 'duration (ly:make-duration log) 'pitch (ly:make-pitch octave step alteration) props))
(define (set-in context symbol value)
  (context-spec-music (make-property-set symbol value) context))
(define (in context id music) (context-spec-music music context id))

;; Prints localAlterations as set in each context at the end of a time step
;; (after the Accidental_engraver of the context, which comes first).
(define (property-engraver context)
  (make-engraver
   ((stop-translation-timestep engraver)
    (let ((here (ly:context-property context 'localAlterations #:default 'unset #:search-ancestors? #f)))
      (if (not (eq? here 'unset))
          (t (ly:context-name context) (ly:context-id context) (show (ly:context-current-moment context)) (show here)))))))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (t tag (grob::name grob) (and source (translator-string source))
         (show (ly:grob-object grob 'accidental-grob #f)))))

(define (run where music)
  (run-engravers
   (bare-layout `((Score Timing_translator ,@(if (eq? where 'Score) '(Accidental_engraver) '())
                         ,property-engraver ,column-engraver ,(recording-engraver report))
                  (Staff ,@(if (eq? where 'Staff) '(Accidental_engraver) '()) ,property-engraver)
                  (Voice ,@(if (eq? where 'Voice) '(Accidental_engraver) '()) Note_heads_engraver ,property-engraver)))
   music)
  (newline))

(t (translator-summary 'Accidental_engraver))

;; Naturals in C major: every note is remembered with the bar number and
;; the moment it ends.
(run 'Staff (seq (note 0 0 2) (note 0 1 1) (note 1 0 2) (chord (note 0 2 0) (note 0 4 0)) (note 0 0 2)))
(run 'Voice (seq (note 0 0 2) (note 0 1 2)))
(run 'Score (seq (note 0 0 2) (note 0 1 2)))

;; Notes without pitch and without accidental-participating heads.
(run 'Staff (seq (make-music 'NoteEvent 'duration (ly:make-duration 2)) (note 0 0 2)
                 (make-music 'SkipEvent 'duration (ly:make-duration 2))))

;; A key signature: its alterations need no accidentals; a change resets
;; what was remembered, also in the contexts above that have a copy.
(run 'Staff (seq (set-in 'Staff 'keyAlterations `((6 . ,FLAT) (3 . ,SHARP)))
                 (altered 0 6 FLAT 2) (altered 0 3 SHARP 2) (note 0 0 2)
                 (set-in 'Staff 'keyAlterations `((6 . ,FLAT)))
                 (altered 1 6 FLAT 2)
                 (set-in 'Score 'localAlterations '((keep . this)))
                 (note 0 1 2)
                 (set-in 'Staff 'keyAlterations `((3 . ,SHARP)))
                 (altered 0 3 SHARP 2)))

;; Two voices and two staves: each origin's contexts are updated up to the
;; outermost one that knows localAlterations.
(run 'Staff (sim (in 'Staff "a" (sim (in 'Voice "one" (seq (note 0 0 2) (note 0 1 2)))
                                     (in 'Voice "two" (seq (note 1 0 1)))))
                 (in 'Staff "b" (seq (note -1 4 2) (note -1 5 2)))))
(run 'Score (sim (in 'Staff "a" (seq (note 0 0 2) (note 0 1 2)))
                 (in 'Staff "b" (seq (note -1 4 2) (note -1 5 2)))))

;; Grace notes end in grace time; a partial measure counts for the bar
;; before.
(run 'Staff (seq (make-music 'GraceMusic 'element (seq (note 0 0 3) (note 0 1 3))) (note 0 2 2)))
(run 'Staff (seq (set-in 'Score 'measurePosition (ly:make-moment -1/4)) (note 0 0 2) (note 0 1 2)))

;; Heads that do not take part.
(run 'Staff (seq (set-in 'Voice 'nullAccidentals #t) (note 0 0 2)))
(run 'Staff (seq (set-in 'Staff 'nullAccidentals #t) (note 0 0 2)))
(run 'Staff (seq (context-spec-music (make-grob-property-override 'NoteHead 'style 'harmonic) 'Voice) (note 0 0 2)
                 (set-in 'Staff 'harmonicAccidentals #f) (note 0 1 2)))

;; The rules: procedures called with the context, the pitch and the bar
;; number; symbols move to the context of that name above.
(define (spy name result)
  (lambda (context pitch barnum)
    (t 'rule name (ly:context-name context) (show pitch) barnum)
    result))
(run 'Staff (seq (set-in 'Staff 'autoAccidentals (list 'Staff (spy 'a '(#f . #f)) 'Score (spy 'b '(#f . #f)) 'Voice 'NoSuchContext (spy 'c '(#f . #f))))
                 (set-in 'Staff 'autoCautionaries (list 'Score (spy 'd '(#f . #f))))
                 (note 0 0 2) (chord (note 0 1 2) (note 0 3 2))))
(run 'Staff (seq (set-in 'Staff 'autoAccidentals '()) (set-in 'Staff 'autoCautionaries '()) (note 0 0 2)))
;; Malformed rule lists.
(ly:expect-warning "accidental typesetting list must begin with context-name: Staff")
(ly:expect-warning "procedure or context-name expected for accidental rule, found \"Staff\"")
(run 'Staff (seq (set-in 'Staff 'autoAccidentals (list "Staff" (spy 'a '(#f . #f)))) (note 0 0 2)))
(ly:expect-warning "procedure or context-name expected for accidental rule, found 5")
(ly:expect-warning "procedure or context-name expected for accidental rule, found (1 . 2)")
(run 'Staff (seq (set-in 'Staff 'autoAccidentals (list 'Staff 5 '(1 . 2))) (set-in 'Staff 'autoCautionaries '()) (note 0 0 2)))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
