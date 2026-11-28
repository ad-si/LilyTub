;;; Arpeggio_engraver: which grob an event makes, conflicting events, and
;;; what the engraver does with the stems it hears of.  Note heads and note
;;; columns are left out: the engraver hands them to layout code
;;; (Side_position_interface::add_support,
;;; Separation_item::add_conditional_item).

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))
(ly:set-option 'warning-as-error #t)

(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (chord . ms) (make-music 'EventChord 'elements ms))
(define (skip) (make-music 'SkipEvent 'duration (ly:make-duration 2)))
(define (arpeggio . props) (apply make-music 'ArpeggioEvent props))
(define (chord-slur) (make-music 'ChordSlurEvent))
(define (non-arpeggiato) (make-music 'NonArpeggiatoEvent))

;; Makes `count` stems in every time step.
(define (stem-engraver count)
  (lambda (context)
    (make-engraver
     ((process-music engraver)
      (do ((i 0 (+ i 1))) ((= i count))
        (ly:engraver-make-grob engraver 'Stem '()))))))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (t tag (grob::name grob) (and source (translator-string source))
         (show (ly:grob-property grob 'cause))
         (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f))
         (show (ly:grob-object grob 'stems #f)))))

(define (run stems music)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,(recording-engraver report))
                  (Voice ,(stem-engraver stems) Arpeggio_engraver)))
   music)
  (newline))

(t (translator-summary 'Arpeggio_engraver))

(run 0 (seq (skip) (skip)))
(run 0 (seq (chord (arpeggio) (skip)) (skip) (chord (chord-slur) (skip)) (chord (non-arpeggiato) (skip))))

;; The first stem becomes the vertical parent; all are collected.
(run 1 (seq (chord (arpeggio) (skip)) (skip)))
(run 3 (seq (chord (chord-slur) (skip)) (chord (non-arpeggiato) (skip))))

;; The same event twice is one event; different ones conflict, and the
;; first decides.
(let ((a (arpeggio)))
  (run 0 (seq (chord a a (skip)))))
(ly:expect-warning "conflict with event: `arpeggio-event'")
(ly:expect-warning "discarding event: `chord-slur-event'")
(run 0 (seq (chord (arpeggio) (chord-slur) (skip))))
(ly:expect-warning "conflict with event: `chord-slur-event'")
(ly:expect-warning "discarding event: `non-arpeggiato-event'")
(ly:expect-warning "conflict with event: `chord-slur-event'")
(ly:expect-warning "discarding event: `arpeggio-event'")
(run 1 (seq (chord (chord-slur) (non-arpeggiato) (arpeggio) (skip))))
(ly:expect-warning "conflict with event: `arpeggio-event'")
(ly:expect-warning "discarding event: `arpeggio-event'")
(run 0 (seq (chord (arpeggio) (arpeggio 'direction 1) (skip))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
