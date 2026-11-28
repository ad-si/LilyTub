;;; Concurrent_hairpin_engraver: which hairpins get to know each other.
;;;
;;; The hairpins are made and ended by a Scheme engraver following a plan:
;;; for each time step the names of the hairpins to start and to end.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(ly:set-option 'warning-as-error #t)

(define (skips n)
  (make-music 'SequentialMusic
              'elements (map (lambda (i) (make-music 'SkipEvent 'duration (ly:make-duration 2))) (iota n))))

(define hairpins '())

(define (hairpin-engraver plan)
  (lambda (context)
    (let ((steps plan))
      (make-engraver
       ((process-music engraver)
        (if (pair? steps)
            (let ((starting (car (car steps)))
                  (ending (cdr (car steps))))
              (set! steps (cdr steps))
              (for-each
               (lambda (name)
                 (ly:engraver-announce-end-grob engraver (assq-ref hairpins name) '()))
               ending)
              (for-each
               (lambda (name)
                 (let ((grob (ly:engraver-make-grob engraver 'Hairpin '())))
                   (ly:grob-set-property! grob 'id (symbol->string name))
                   (set! hairpins (acons name grob hairpins))))
               starting))))))))

(define (report tag grob source)
  (if (eq? (grob::name grob) 'Hairpin)
      (t tag (ly:grob-property grob 'id) (and source (translator-string source)))))

(define (run-hairpins where plan)
  (set! hairpins '())
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,@(if (eq? where 'Score) '(Concurrent_hairpin_engraver) '())
                         ,(recording-engraver report))
                  (Staff ,@(if (eq? where 'Staff) '(Concurrent_hairpin_engraver) '()))
                  (Voice ,(hairpin-engraver plan))))
   (skips (length plan)))
  (for-each
   (lambda (entry)
     (let ((others (ly:grob-object (cdr entry) 'concurrent-hairpins #f)))
       (t (car entry) (and others (map (lambda (g) (ly:grob-property g 'id)) (ly:grob-array->list others))))))
   (reverse hairpins))
  (newline))

(t (translator-summary 'Concurrent_hairpin_engraver))

;; A lone hairpin knows nobody.
(run-hairpins 'Score '(((a)) (())))

;; Hairpins starting together know each other, in order of arrival.
(run-hairpins 'Score '(((a b c)) (())))

;; A hairpin starting later meets those still going on, and they meet it.
(run-hairpins 'Score '(((a)) ((b)) ((c d)) (())))

;; An ended hairpin is forgotten from the step of its end on, also for the
;; hairpins starting in that step.
(run-hairpins 'Score '(((a b)) ((c) a) ((d) b c) ((e)) (())))

;; Ending a hairpin twice, or one that never arrived, changes nothing.
(run-hairpins 'Score '(((a)) (() a) ((b) a) ((c)) (())))

;; The engraver works in any context above the hairpins.
(run-hairpins 'Staff '(((a)) ((b) a) ((c)) (())))

(ly:set-option 'warning-as-error #f)
