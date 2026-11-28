;;; Completion_heads_engraver: notes split at bar lines and completion
;;; units.
;;;
;;; The pieces of a split note are tied, and Tie::set_head is layout code
;;; that is not ported yet, so the scenarios here are those where no tie is
;;; made: notes that are not split, and notes joined by another note while
;;; they are split (then the engraver sees a different number of notes
;;; before and after, and makes no ties).  The splitting itself is the same
;;; code as in Completion_rest_engraver; see completion-rest-engraver.scm.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (note dur octave step . props)
  (apply make-music 'NoteEvent 'duration dur 'pitch (ly:make-pitch octave step) props))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (sim . ms) (make-music 'SimultaneousMusic 'elements ms))
(define (skip dur) (make-music 'SkipEvent 'duration dur))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define (in-one-voice music) (context-spec-music music 'Voice "one"))
(define dur ly:make-duration)

(define (now context) (show (ly:context-current-moment context)))

;; Every grob when it is announced, with what the engraver wrote into its
;; (possibly cloned) event.
(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (if (eq? tag 'new)
          (let ((cause (ly:grob-property grob 'cause)))
            (t (now (ly:translator-context source)) (grob::name grob) (translator-string source)
               (ly:grob-property grob 'staff-position)
               (if (ly:stream-event? cause)
                   (map (lambda (sym) (show (ly:event-property cause sym))) '(duration length duration-log pitch autosplit-end))
                   (show cause))))
          (if (eq? tag 'end)
              (t 'end (grob::name grob))))))

;; The context property the engraver writes, at each time step.
(define (busy-engraver context)
  (make-engraver
   ((process-music engraver)
    (t (now context) 'completionBusy (ly:context-property context 'completionBusy 'unset)))))

(define (run title music)
  (t title)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,(recording-engraver report))
                  (Voice Completion_heads_engraver ,busy-engraver)))
   music))

(ly:set-option 'warning-as-error #t)

(t (translator-summary 'Completion_heads_engraver))

(run "within a measure" (seq (note (dur 2) 0 0) (note (dur 1 1) 0 4) (note (dur 2) -1 6)))
(run "middle C position"
     (seq (set-in 'Voice 'middleCPosition -6) (note (dur 1) 1 2) (make-music 'NoteEvent 'duration (dur 1))
          (set-in 'Voice 'middleCPosition 1) (note (dur 0) 0 3)))
(run "chord" (seq (make-event-chord (list (note (dur 0) 0 0) (note (dur 0) 0 2) (note (dur 0) 0 4))) (note (dur 0) 1 0)))
(run "no timing" (seq (set-in 'Score 'timing #f) (note (dur 0 1) 0 1) (note (dur -1) 0 2)))
(run "infinite measure length" (seq (set-in 'Score 'measureLength +inf.0) (note (dur 0 1) 0 1) (note (dur -1) 0 2)))
(run "grace notes are not continued" (seq (note (dur 2) 0 0) (make-grace-music (seq (note (dur 0 1) 0 1) (note (dur 3) 0 2))) (note (dur 1 1) 0 3)))
(run "a note joining a note being split"
     (in-one-voice (sim (note (dur 0 1) 0 0) (seq (skip (dur 2)) (note (dur 1) 0 4)))))
(run "a note joining a note being split, with a completion unit"
     (seq (set-in 'Voice 'completionUnit 1/4)
          (in-one-voice (sim (note (dur 0 1) 0 0) (seq (skip (dur 3)) (note (dur 1) 0 4))))))
(run "completion factor as procedure"
     (seq (set-in 'Voice 'completionFactor (lambda (context d) (t 'factor-of (ly:context-name context) (show d)) 2/3))
          (note (dur 2 0 2/3) 0 0) (note (dur 2 0 2/3) 0 1) (note (dur 2 0 2/3) 0 2)))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
