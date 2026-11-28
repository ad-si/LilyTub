;;; Caesura_engraver: how the caesura type is evaluated and re-evaluated.
;;;
;;; The grobs themselves are out of reach here: a BreathingSign needs
;;; Breathing_sign::set_breath_properties and a CaesuraScript needs
;;; make_script_from_event (lily/script-engraver.cc), which are ported
;;; elsewhere.  The scenarios stay clear of both.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(ly:set-option 'warning-as-error #t)

(define (note) (make-music 'NoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch 0 0)))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (chord . ms) (make-music 'EventChord 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define (caesura . articulation-types)
  (make-music 'CaesuraEvent
              'articulations (map (lambda (type) (make-music 'ArticulationEvent 'articulation-type type))
                                  articulation-types)))

;; Makes a grob of the given kind in every time step with a caesura.
(define (bar-engraver kind)
  (lambda (context)
    (let ((seen #f))
      (make-engraver
       (listeners ((caesura-event engraver event) (set! seen #t)))
       ((process-music engraver)
        (if (and seen kind) (ly:engraver-make-grob engraver kind '())))
       ((stop-translation-timestep engraver) (set! seen #f))))))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (t tag (grob::name grob) (and source (translator-string source)))))

(define (step-engraver context)
  (make-engraver
   ((start-translation-timestep engraver)
    (t 'moment (show (ly:context-current-moment context))))))

;; A caesuraTypeTransform that shows what it is asked and answers with
;; (answer props observations).
(define (transform answer)
  (lambda (context props observations)
    (t 'transform (ly:context-name context) props observations)
    (answer props observations)))

(define (run-caesuras bar-kind music)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,step-engraver ,(recording-engraver report))
                  (Staff Caesura_engraver ,(bar-engraver bar-kind))))
   music)
  (ly:check-expected-warnings)
  (newline))

(define (unchanged props observations) props)

(t (translator-summary 'Caesura_engraver))

;; Nothing to notate: no grobs.  The type is evaluated once per caesura.
(run-caesuras #f (seq (set-in 'Staff 'caesuraType '())
                      (set-in 'Staff 'caesuraTypeTransform (transform unchanged))
                      (note) (caesura) (note) (caesura) (note)))

;; Without transform the type is taken as it is.
(run-caesuras 'BarLine (seq (set-in 'Staff 'caesuraType '((nothing . known)))
                            (set-in 'Staff 'caesuraTypeTransform #f)
                            (note) (caesura) (note)))

;; A bar line is an observation, and the type is evaluated again.
(run-caesuras 'BarLine (seq (set-in 'Staff 'caesuraType '((underlying-bar-line . "|")))
                            (set-in 'Staff 'caesuraTypeTransform (transform unchanged))
                            (note) (caesura) (note)))

;; A span bar is none.
(run-caesuras 'SpanBar (seq (set-in 'Staff 'caesuraType '())
                            (set-in 'Staff 'caesuraTypeTransform (transform unchanged))
                            (note) (caesura) (note)))

;; The articulations of the user are passed to the transform as symbols,
;; in order; one whose type is no symbol is left out.  Here the transform
;; allows none of them.
(run-caesuras 'BarLine (seq (set-in 'Staff 'caesuraType '((scripts)))
                            (set-in 'Staff 'caesuraTypeTransform
                                    (transform (lambda (props observations)
                                                 (assq-set! (alist-copy props) 'articulations '()))))
                            (note) (caesura 'fermata "shortfermata" 'henzelongfermata) (note)))

;; Script types that are no symbols are refused, each time the grobs are
;; made: once for the caesura and, with a bar line, once more because the
;; bar line becomes the parent.
(for-each (lambda (i)
            (ly:expect-warning "caesura script type must be a symbol: \"fermata\"")
            (ly:expect-warning "caesura script type must be a symbol: 7"))
          '(1 2))
(run-caesuras 'BarLine (seq (set-in 'Staff 'caesuraType '((scripts . ("fermata" 7))))
                            (set-in 'Staff 'caesuraTypeTransform #f)
                            (note) (caesura) (note)))

(ly:expect-warning "caesura script type must be a symbol: (a . b)")
(run-caesuras #f (seq (set-in 'Staff 'caesuraType '((scripts . ((a . b)))))
                      (set-in 'Staff 'caesuraTypeTransform #f)
                      (note) (caesura) (note)))

;; When the bar line changes the answer of the transform, the grobs are
;; made anew (here: refused anew).
(ly:expect-warning "caesura script type must be a symbol: \"x\"")
(run-caesuras 'BarLine (seq (set-in 'Staff 'caesuraType '())
                            (set-in 'Staff 'caesuraTypeTransform
                                    (transform (lambda (props observations)
                                                 (if (memq 'bar-line observations)
                                                     (acons 'scripts '("x") props)
                                                     props))))
                            (note) (caesura) (note)))

;; Of two different caesuras in one step the first is heard; equal ones
;; are one.
(ly:expect-warning "conflict with event: `caesura-event'")
(ly:expect-warning "discarding event: `caesura-event'")
(run-caesuras #f (seq (set-in 'Staff 'caesuraType '())
                      (set-in 'Staff 'caesuraTypeTransform (transform unchanged))
                      (note)
                      (caesura) (caesura 'fermata)
                      (note)
                      (caesura) (caesura)
                      (note)))

(ly:set-option 'warning-as-error #f)
