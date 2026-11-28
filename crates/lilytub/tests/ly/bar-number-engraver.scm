;;; Bar_number_engraver: when it makes BarNumber and CenteredBarNumber
;;; grobs and what it stores in them.  The score consists of the
;;; Bar_number_engraver and the Timing_translator (in Score), the
;;; Bar_engraver (in Staff) and Scheme engravers that record.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (report tag grob source)
  (case (grob::name grob)
    ((BarNumber)
     (case tag
       ((new) (t 'bar-number (show (ly:grob-property-data grob 'text)) (show (ly:grob-property grob 'cause)) (translator-string source)))
       ((step) (t 'bar-number-at-end (show (ly:grob-property-data grob 'break-visibility))
                  (show (ly:grob-object grob 'side-support-elements #f))))))
    ((CenteredBarNumber)
     (case tag
       ((new end)
        (t 'centered tag (show (ly:grob-property-data grob 'text)) (show (ly:spanner-bound grob LEFT)) (show (ly:spanner-bound grob RIGHT))
           (show (ly:grob-parent grob X #f))))))
    ((BarLine) (if (eq? tag 'new) (t 'bar-line)))))

;; Like Paper_column_engraver, allows breaks again after each time step.
;; Also announces the moment, and stands in for the
;; Staff_collecting_engraver with something recognizable.
(define (score-probe context)
  (make-engraver
   ((initialize engraver)
    (ly:context-set-property! context 'stavesFound (list (ly:context-property context 'currentCommandColumn))))
   ((process-music engraver)
    (t 'process-music (show (ly:context-current-moment context)) (ly:context-property context 'forbidBreak)))
   ((stop-translation-timestep engraver) (ly:context-unset-property context 'forbidBreak))))

(define layout
  (bare-layout `((Score Timing_translator ,column-engraver ,score-probe Bar_number_engraver ,(recording-engraver report))
                 (Staff Bar_engraver))))

(define (note . dur) (make-music 'NoteEvent 'duration (apply ly:make-duration dur) 'pitch (ly:make-pitch 0 0)))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (set-score sym val) (context-spec-music (make-property-set sym val) 'Score))
(define (unset-score sym) (context-spec-music (make-property-unset sym) 'Score))
(define (override-bar-number sym val) (context-spec-music (make-grob-property-override 'BarNumber sym val) 'Score))

(define (scenario title music)
  (t '---- title)
  (run-engravers layout music))

(define (loud-visibility bar-number measure-position)
  (t 'visibility bar-number (show measure-position))
  (odd? bar-number))

(define (loud-formatter bar-number measure-position alternative-index context)
  (t 'formatter bar-number (show measure-position) alternative-index (show context))
  (list 'formatted bar-number alternative-index))

(ly:set-option 'warning-as-error #t)

(scenario "default settings" (seq (note 0) (note 1) (note 1) (note 0)))

(scenario "all bar numbers"
          (seq (set-score 'barNumberVisibility all-bar-numbers-visible) (note 0) (note 0) (note 0)))

(scenario "the procedures and their arguments"
          (seq (set-score 'barNumberVisibility loud-visibility) (set-score 'barNumberFormatter loud-formatter)
               (note 0) (note 0) (note 0)
               (set-score 'alternativeNumber 2) (note 0) (note 0)
               (set-score 'alternativeNumberingStyle 'numbers-with-letters) (note 0) (note 0)
               (set-score 'alternativeNumber 0) (note 0) (note 0)
               (set-score 'alternativeNumberingStyle 'numbers) (note 0) (note 0)))

(scenario "breaks allowed between bar lines"
          (seq (set-score 'forbidBreakBetweenBarLines #f) (set-score 'barNumberVisibility all-bar-numbers-visible)
               (note 1) (note 1)
               (override-bar-number 'break-visibility #(#t #t #f)) (note 1) (note 1)
               (override-bar-number 'break-visibility (lambda (grob) #(#f #t #t))) (note 1) (note 1)
               (override-bar-number 'break-visibility (lambda (grob) 'no-vector)) (note 1) (note 1)))

(scenario "forced breaks"
          (seq (set-score 'barNumberVisibility all-bar-numbers-visible)
               (note 1) (set-score 'forceBreak #t) (note 1) (note 1) (set-score 'forceBreak #f) (note 1) (note 1)))

(scenario "nothing to number with"
          (seq (set-score 'barNumberVisibility all-bar-numbers-visible)
               (note 0) (unset-score 'barNumberFormatter) (note 0)
               (unset-score 'currentBarNumber) (note 0)
               (set-score 'currentBarNumber 7) (unset-score 'barNumberVisibility) (note 0)
               (set-score 'barNumberVisibility all-bar-numbers-visible) (unset-score 'measurePosition) (note 0) (note 0)))

(scenario "centered bar numbers"
          (seq (set-score 'centerBarNumbers #t) (set-score 'barNumberVisibility all-bar-numbers-visible)
               (note 0) (note 1) (note 1) (note 0)
               (set-score 'barNumberVisibility loud-visibility) (note 0) (note 0) (note 0) (note 0)))

(scenario "centered bar numbers, breaks allowed between bar lines"
          (seq (set-score 'centerBarNumbers #t) (set-score 'forbidBreakBetweenBarLines #f)
               (set-score 'barNumberVisibility all-bar-numbers-visible)
               (note 1) (note 1) (note 1) (note 1)))

;; Neither true nor false: no numbers at breaks without bar line, but
;; centered numbers at bar lines.
(scenario "centerBarNumbers unset"
          (seq (unset-score 'centerBarNumbers) (set-score 'forbidBreakBetweenBarLines #f)
               (set-score 'barNumberVisibility all-bar-numbers-visible)
               (note 1) (note 1) (note 1) (note 1)))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
