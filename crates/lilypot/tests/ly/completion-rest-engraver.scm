;;; Completion_rest_engraver: rests split at bar lines and completion units.
;;; The engraver calls no layout code, so whole scores run.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (rest dur . props) (apply make-music 'RestEvent 'duration dur props))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (sim . ms) (make-music 'SimultaneousMusic 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define dur ly:make-duration)

(define (now context) (show (ly:context-current-moment context)))

;; Every rest when it is announced, with what the engraver wrote into its
;; (possibly cloned) event.
(define (report tag grob source)
  (if (eq? tag 'new)
      (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
          (let ((cause (ly:grob-property grob 'cause)))
            (t (now (ly:translator-context source)) (grob::name grob) (translator-string source)
               (ly:grob-property grob 'staff-position)
               (map (lambda (sym) (show (ly:event-property cause sym))) '(duration length duration-log pitch autosplit-end)))))))

;; The context property the engraver writes, at each time step.
(define (busy-engraver context)
  (make-engraver
   ((process-music engraver)
    (t (now context) 'restCompletionBusy (ly:context-property context 'restCompletionBusy 'unset)))))

(define (run title music)
  (t title)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,(recording-engraver report))
                  (Voice Completion_rest_engraver ,busy-engraver)))
   music))

(ly:set-option 'warning-as-error #t)

(t (translator-summary 'Completion_rest_engraver))

(run "within a measure" (seq (rest (dur 2)) (rest (dur 1 1)) (rest (dur 2))))
(run "across bar lines" (seq (rest (dur 0 1)) (rest (dur -1)) (rest (dur 2))))
(run "5/8 left in 3/4" (seq (set-in 'Score 'measureLength 3/4) (rest (dur 3)) (rest (dur 0 0 11/8))))
(run "completion unit, inside and at the start of units"
     (seq (set-in 'Voice 'completionUnit 1/4) (rest (dur 3)) (rest (dur 0)) (rest (dur 3)) (rest (dur 1 2))))
(run "completion unit of three eighths" (seq (set-in 'Voice 'completionUnit 3/8) (rest (dur 0 1)) (rest (dur 2))))
(run "scaled duration" (seq (rest (dur 0 0 3/2)) (rest (dur 2 0 2/3)) (rest (dur 2 0 2/3)) (rest (dur 2 0 2/3))))
(run "completion factor as number" (seq (set-in 'Voice 'completionFactor 3/2) (rest (dur 0 0 3/2)) (rest (dur 1))))
(run "completion factor as procedure"
     (seq (set-in 'Voice 'completionFactor
                  (lambda (context d) (t 'factor-of (ly:context-name context) (show d)) (if (= 1 (ly:duration-log d)) 1/2 'none)))
          (rest (dur 1 0 5/2)) (rest (dur 0 1))))
(run "no timing" (seq (set-in 'Score 'timing #f) (rest (dur 0 1)) (rest (dur -1))))
(run "partial measure" (seq (set-in 'Score 'measurePosition (ly:make-moment -1/4)) (rest (dur 0)) (rest (dur 1))))
(run "grace rests" (seq (rest (dur 2)) (make-grace-music (seq (rest (dur 0 1)) (rest (dur 3)))) (rest (dur 0))))
(run "pitched rests"
     (seq (rest (dur 0 1) 'pitch (ly:make-pitch 0 4)) (set-in 'Voice 'middleCPosition -6) (rest (dur 1) 'pitch (ly:make-pitch 1 0))
          (rest (dur 1))))
(run "two rests at once" (sim (rest (dur 0 1)) (rest (dur 1))))
(run "a rest joining a split rest" (sim (rest (dur 0 1)) (seq (make-music 'SkipEvent 'duration (dur 2)) (rest (dur 0)))))
(run "infinite measure length" (seq (set-in 'Score 'measureLength +inf.0) (rest (dur 0 1)) (rest (dur -1))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
