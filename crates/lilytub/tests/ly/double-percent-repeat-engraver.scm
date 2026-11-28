;;; Double_percent_repeat_engraver: the sign over the bar line between the
;;; two measures of a repeated pair, and the break it forbids.
;;;
;;; A repeat counter needs Side_position_interface::add_support, which is
;;; layout code that is not ported yet; the counter is only reached here
;;; with a visibility procedure that refuses it.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (note dur) (make-music 'NoteEvent 'duration dur 'pitch (ly:make-pitch 0 0)))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define (percent count . ms) (make-music 'PercentRepeatedMusic 'repeat-count count 'element (apply seq ms)))
(define dur ly:make-duration)

(define (now context) (show (ly:context-current-moment context)))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (if (eq? tag 'step)
          (t 'step (grob::name grob) 'parents (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f))
             'text (ly:grob-property grob 'text))
          (let ((cause (ly:grob-property grob 'cause)))
            (t (now (ly:translator-context source)) tag (grob::name grob) (translator-string source)
               (show cause) (map (lambda (sym) (show (ly:event-property cause sym))) '(repeat-count length)))))))

;; The context property the engraver writes, at each time step.  Nothing
;; resets it here: that is the job of Paper_column_engraver.
(define (break-engraver context)
  (make-engraver
   ((process-music engraver)
    (t (now context) 'forbidBreak (ly:context-property context 'forbidBreak 'unset)))))

(define (run title music)
  (t title)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,break-engraver ,(recording-engraver report))
                  (Voice Double_percent_repeat_engraver)))
   music))

(ly:set-option 'warning-as-error #t)

(t (translator-summary 'Double_percent_repeat_engraver))

(run "two measures three times" (percent 3 (note (dur 0)) (note (dur 0))))
(run "in 3/4" (seq (set-in 'Score 'measureLength 3/4) (note (dur 1 1)) (percent 2 (note (dur 1 1)) (note (dur 2)) (note (dur 1)))))
(run "one measure and four measures make no double percent"
     (seq (percent 2 (note (dur 0))) (percent 2 (note (dur -1)) (note (dur -1)))))
(run "counting, but the counter is not visible"
     (seq (set-in 'Score 'countPercentRepeats #t)
          (set-in 'Score 'repeatCountVisibility (lambda (count context) (t 'visible? count (ly:context-name context)) #f))
          (percent 4 (note (dur -1)))))
(run "measure length changing under the repeat"
     (percent 2 (note (dur 0)) (set-in 'Score 'measureLength 1/2) (note (dur 1)) (note (dur 1))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
