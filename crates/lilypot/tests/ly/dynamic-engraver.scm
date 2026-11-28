;;; Dynamic_engraver: hairpins, dynamic text spanners and dynamic texts,
;;; their bounds and parents.  The engraver calls no unported layout code,
;;; so whole scores run.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (note dur . articulations)
  (make-music 'NoteEvent 'duration dur 'pitch (ly:make-pitch 0 0) 'articulations articulations))
(define (rest dur . articulations)
  (make-music 'RestEvent 'duration dur 'articulations articulations))
(define (skip dur . articulations)
  (make-music 'SkipEvent 'duration dur 'articulations articulations))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (sim . ms) (make-music 'SimultaneousMusic 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define (override grob prop val) (context-spec-music (make-grob-property-override grob prop val) 'Voice))
(define q (ly:make-duration 2))

(define (cresc . props) (apply make-music 'CrescendoEvent 'span-direction START props))
(define (decresc . props) (apply make-music 'DecrescendoEvent 'span-direction START props))
(define (end-cresc) (make-music 'CrescendoEvent 'span-direction STOP))
(define (end-decresc) (make-music 'DecrescendoEvent 'span-direction STOP))
(define (dynamic text) (make-music 'AbsoluteDynamicEvent 'text text))
(define (break-span) (make-music 'BreakDynamicSpanEvent))

(define (now context) (show (ly:context-current-moment context)))

(define seen '())

;; A grob when it is announced, when its end is announced, and its state at
;; the end of the time step.
(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (case tag
        ((new)
         (set! seen (cons grob seen))
         (t (now (ly:translator-context source)) 'new (grob::name grob) (translator-string source)
            (show (ly:grob-property grob 'cause))))
        ((end)
         (t (now (ly:translator-context source)) 'end (grob::name grob) (translator-string source)
            (show (ly:grob-property grob 'cause))))
        (else
         (if (ly:spanner? grob)
             (t 'step (grob::name grob)
                'bounds (show (ly:spanner-bound grob LEFT)) (show (ly:spanner-bound grob RIGHT))
                'parents (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f))
                'broken (ly:grob-property grob 'spanner-broken)
                'text (ly:grob-property grob 'text)
                'adjacent (show (ly:grob-object grob 'adjacent-spanners #f)))
             (t 'step (grob::name grob)
                'parents (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f))
                'text (ly:grob-property grob 'text)))))))

;; Stands in for the engravers of note heads, rests and note columns: a
;; note column with a note head for each note, and one with a rest for
;; each rest.
(define (note-column-engraver context)
  (let ((notes '()) (rests '()))
    (make-engraver
     (listeners
      ((note-event engraver event) (set! notes (cons event notes)))
      ((rest-event engraver event) (set! rests (cons event rests))))
     ((process-music engraver)
      (for-each
       (lambda (event)
         (let ((column (ly:engraver-make-grob engraver 'NoteColumn '()))
               (head (ly:engraver-make-grob engraver 'NoteHead event)))
           (ly:pointer-group-interface::add-grob column 'note-heads head)))
       notes)
      (for-each
       (lambda (event)
         (let ((column (ly:engraver-make-grob engraver 'NoteColumn '()))
               (rest (ly:engraver-make-grob engraver 'Rest event)))
           (ly:grob-set-object! column 'rest rest)))
       rests))
     ((stop-translation-timestep engraver)
      (set! notes '())
      (set! rests '())))))

(define (run title music)
  (t title)
  (set! seen '())
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,(recording-engraver report))
                  (Voice ,note-column-engraver Dynamic_engraver)))
   music)
  ;; The spanners at the end: the right bound is set after the step in
  ;; which the spanner was made.  A dead grob has no interfaces left.
  (for-each
   (lambda (grob)
     (if (ly:spanner? grob)
         (t 'finally (grob::name grob)
            'alive (pair? (ly:grob-interfaces grob))
            'bounds (show (ly:spanner-bound grob LEFT)) (show (ly:spanner-bound grob RIGHT))
            'broken (ly:grob-property grob 'spanner-broken)
            'text (ly:grob-property grob 'text)
            'adjacent (show (ly:grob-object grob 'adjacent-spanners #f)))))
   (reverse seen)))

(ly:set-option 'warning-as-error #t)

(t (translator-summary 'Dynamic_engraver))

(run "hairpin over notes" (seq (note q (cresc)) (note q) (note q (end-cresc)) (note q)))
(run "hairpin over skips: bounds are columns" (seq (skip q (decresc)) (skip q) (skip q (end-decresc))))
(run "hairpin over rests" (seq (rest q (cresc)) (rest q (end-cresc))))
(run "absolute dynamics on a note, a rest and a skip" (seq (note q (dynamic "f")) (rest q (dynamic "p")) (skip q (dynamic "mf"))))
(run "hairpin between dynamics" (seq (note q (dynamic "p") (cresc)) (note q) (note q (dynamic "f"))))
(run "hairpin ended by the next hairpin" (seq (note q (cresc)) (note q (decresc)) (note q (cresc)) (note q (end-cresc))))
(run "stop and start at once" (seq (note q (cresc)) (note q (end-cresc) (decresc)) (note q (end-decresc) (dynamic "pp"))))
(run "text spanners from the context"
     (seq (set-in 'Voice 'crescendoSpanner 'text) (set-in 'Voice 'crescendoText "cresc.")
          (set-in 'Voice 'decrescendoSpanner 'text)
          (note q (cresc)) (note q (decresc)) (note q (end-decresc))))
(run "text spanner and hairpin from the events"
     (seq (set-in 'Voice 'decrescendoSpanner 'text) (set-in 'Voice 'decrescendoText "dim.")
          (note q (cresc 'span-type 'text 'span-text "poco")) (note q (decresc 'span-type 'hairpin))
          (note q (decresc 'span-text 5)) (note q (cresc 'span-type 'text 'span-text (markup #:italic "molto")))
          (note q (end-cresc))))
(run "text spanner without line" (seq (override 'DynamicTextSpanner 'style 'none) (note q (cresc 'span-type 'text)) (note q (end-cresc))))
(run "break the running spanner" (seq (note q (cresc)) (note q (break-span)) (note q (end-cresc))))
(run "break the spanner that starts" (seq (note q (cresc) (break-span)) (note q (end-cresc)) (note q (break-span))))
(ly:expect-warning "unknown crescendo style: foo")
(run "unknown style" (seq (set-in 'Voice 'crescendoSpanner 'foo) (note q (cresc)) (note q (end-cresc))))
(ly:expect-warning "unknown crescendo style: \"line\"")
(run "unknown style from the event" (seq (note q (decresc 'span-type "line")) (note q (end-decresc))))
(ly:expect-warning "unterminated crescendo")
(run "unterminated crescendo" (seq (note q (cresc)) (note q)))
(ly:expect-warning "unterminated decrescendo")
(run "unterminated text decrescendo" (seq (note q) (note q (decresc 'span-type 'text))))
(ly:expect-warning "conflict with event: `absolute-dynamic-event'")
(ly:expect-warning "discarding event: `absolute-dynamic-event'")
(run "two dynamics at once" (seq (note q (dynamic "f") (dynamic "p")) (note q (dynamic "f") (dynamic "f"))))
(ly:expect-warning "conflict with event: `crescendo-event'")
(ly:expect-warning "discarding event: `decrescendo-event'")
(run "two hairpins at once" (seq (note q (cresc) (decresc)) (note q (end-cresc))))
(run "stop without start" (seq (note q (end-cresc)) (note q (dynamic "f"))))
(run "two voices" (sim (seq (note q (cresc)) (note q (end-cresc))) (seq (note q (dynamic "f")) (note q (decresc)) (note q (end-decresc)))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
