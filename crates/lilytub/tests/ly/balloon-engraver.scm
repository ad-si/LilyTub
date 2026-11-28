;;; Balloon_engraver: balloons for grobs named by an event of the time step
;;; and for grobs whose cause carries an annotation as articulation.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))
(ly:set-option 'warning-as-error #t)

(define (note step . props)
  (apply make-music 'NoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch 0 step) props))
(define (annotation symbol text)
  (make-music 'AnnotateOutputEvent 'symbol symbol 'X-offset 1 'Y-offset 2 'text text))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (chord . ms) (make-music 'EventChord 'elements ms))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (t tag (grob::name grob) (and source (translator-string source))
         (show (ly:grob-property grob 'cause))
         (show (ly:grob-object grob 'sticky-host #f))
         (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f))
         (and (ly:stream-event? (ly:grob-property grob 'cause))
              (show (ly:event-property (ly:grob-property grob 'cause) 'text))))))

(define (run where music)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,@(if (eq? where 'Score) '(Balloon_engraver) '()) ,(recording-engraver report))
                  (Staff ,@(if (eq? where 'Staff) '(Balloon_engraver) '()))
                  (Voice Note_heads_engraver Dot_column_engraver ,@(if (eq? where 'Voice) '(Balloon_engraver) '()))))
   music)
  (newline))

(t (translator-summary 'Balloon_engraver))

;; Nothing to annotate.
(run 'Voice (seq (note 0) (note 1)))

;; \balloonGrobText: an event naming the grob, for one time step.
(run 'Voice (seq (chord (annotation 'NoteHead "first") (note 0)) (note 1)))
(run 'Score (seq (chord (annotation 'NoteHead "first") (note 0) (note 2)) (note 1)))
(run 'Staff (seq (chord (annotation 'NoteHead "a") (annotation 'NoteHead "b") (note 0))))

;; No grob of that name, and a name that is not a grob's.
(run 'Voice (seq (chord (annotation 'Stem "none") (note 0))))

;; \balloonText: an articulation of the event that causes the grob.
(run 'Voice (seq (note 0 'articulations (list (annotation 'ignored "art"))) (note 1)))
(run 'Voice (seq (chord (annotation 'NoteHead "both") (note 0 'articulations (list (annotation 'ignored "art") (make-music 'ArticulationEvent 'articulation-type 'staccato))))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
