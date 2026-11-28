;;; Page layout: ly:get-spacing-spec, the spacing spec between two lines
;;; (vertical axis groups) of a system.
;;;
;;; The grobs are made as in grobs.scm: in LilyPond inside a Scheme
;;; engraver of a throw-away score, in LilyTub with lilytub:make-grob.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (try thunk) (catch #t thunk (lambda (key . args) (list key args))))

;; Runs (body make-grob make-grob-from-alist layout).
(define (with-grob-factory body)
  (if (defined? 'lilytub:make-grob)
      (let ((layout (ly:make-output-def)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (body (lambda (name) (lilytub:make-grob name layout))
              (lambda (alist) (lilytub:make-grob alist layout))
              layout))
      (let* ((done #f)
             (layout (ly:output-def-clone $defaultlayout))
             (eng (lambda (context)
                    (make-engraver
                     ((process-music engraver)
                      (if (not done)
                          (begin
                            (set! done #t)
                            (body (lambda (name) (ly:engraver-make-grob engraver name '()))
                                  (lambda (alist)
                                    (set-object-property! 'LilytubTestGrob 'translation-type? ly:grob-properties?)
                                    (set-object-property! 'LilytubTestGrob 'is-grob? #t)
                                    (ly:context-set-property! context 'LilytubTestGrob (ly:make-grob-properties alist))
                                    (ly:engraver-make-grob engraver 'LilytubTestGrob '()))
                                  layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

(define (line-meta name)
  `(meta . ((name . ,name) (classes . (Spanner)) (interfaces . (grob-interface axis-group-interface)))))

(define (spacing-tests make-grob make-grob-from-alist layout)
  (ly:set-option 'warning-as-error #t)

  (let* ((staff (lambda (name . more)
                  (make-grob-from-alist
                   `((staff-staff-spacing . ((basic-distance . 9) (minimum-distance . 8) (padding . 1) (staff . ,name)))
                     ,@more
                     ,(line-meta name)))))
         (line (lambda (name affinity . more)
                 (make-grob-from-alist
                  `(,@more
                    (staff-affinity . ,affinity)
                    (staff-staff-spacing . ((basic-distance . 1) (wrong . ,name)))
                    (nonstaff-relatedstaff-spacing . ((basic-distance . 5) (related . ,name)))
                    (nonstaff-unrelatedstaff-spacing . ((padding . 0.5) (unrelated . ,name)))
                    (nonstaff-nonstaff-spacing . ((minimum-distance . 2) (nonstaff . ,name)))
                    ,(line-meta name)))))
         (s1 (staff 's1))
         (s2 (staff 's2))
         (up (line 'up 1))
         (down (line 'down -1))
         (center (line 'center 0))
         (up2 (line 'up2 1))
         (down2 (line 'down2 -1))
         (stretchy (line 'stretchy -1 '(nonstaff-unrelatedstaff-spacing . ((stretchability . 3) (unrelated . stretchy)))))
         (stretchy-up (line 'stretchy-up 1 '(nonstaff-unrelatedstaff-spacing . ((unrelated . stretchy-up) (stretchability . 4)))))
         (all (list s1 s2 up down center up2 down2 stretchy stretchy-up)))

    ;; ---- staff to staff, staff to line, line to staff ----
    (t (ly:get-spacing-spec s1 s2) (ly:get-spacing-spec s2 s1) (ly:get-spacing-spec s1 s1))
    (t (ly:get-spacing-spec s1 up) (ly:get-spacing-spec s1 down) (ly:get-spacing-spec s1 center))
    (t (ly:get-spacing-spec up s1) (ly:get-spacing-spec down s1) (ly:get-spacing-spec center s1))
    (t (ly:get-spacing-spec s1 stretchy) (ly:get-spacing-spec stretchy-up s1) (ly:get-spacing-spec stretchy s1) (ly:get-spacing-spec s1 stretchy-up))

    ;; ---- line to line; affinities that do not decrease are reported once ----
    (t (ly:get-spacing-spec up up2) (ly:get-spacing-spec down down2) (ly:get-spacing-spec center center))
    (t (ly:get-spacing-spec up down) (ly:get-spacing-spec up center) (ly:get-spacing-spec center down))
    (t (ly:get-spacing-spec stretchy-up down) (ly:get-spacing-spec stretchy-up stretchy))
    (ly:expect-warning "staff-affinities should only decrease")
    (t (ly:get-spacing-spec down up))
    (t (ly:get-spacing-spec down center) (ly:get-spacing-spec center up) (ly:get-spacing-spec down stretchy-up))

    ;; ---- every pair: the stretchability that is added is not stored ----
    (for-each (lambda (a) (t (map (lambda (b) (assq-ref (ly:get-spacing-spec a b) 'stretchability)) all))) all)
    (t (ly:grob-property stretchy 'nonstaff-unrelatedstaff-spacing) (ly:grob-property down 'nonstaff-unrelatedstaff-spacing))

    ;; ---- values that are no alists, callbacks, missing properties ----
    (let* ((count 0)
           (odd-staff (make-grob-from-alist `((staff-staff-spacing . ,(lambda (grob) (set! count (1+ count)) (list 'called count)))
                                              ,(line-meta 'odd-staff))))
           (bare (make-grob-from-alist (list (line-meta 'bare))))
           (bare-line (make-grob-from-alist `((staff-affinity . -1) ,(line-meta 'bare-line))))
           (bare-up (make-grob-from-alist `((staff-affinity . 1) ,(line-meta 'bare-up))))
           (real-affinity (make-grob-from-alist `((staff-affinity . 1.0) (nonstaff-relatedstaff-spacing . related)
                                                  (nonstaff-unrelatedstaff-spacing . ((a . 1))) ,(line-meta 'real-affinity))))
           (symbol-affinity (make-grob-from-alist `((staff-affinity . up) (staff-staff-spacing . symbol) ,(line-meta 'symbol-affinity))))
           (false-affinity (make-grob-from-alist `((staff-affinity . #f) (staff-staff-spacing . false) ,(line-meta 'false-affinity))))
           (pure (make-grob-from-alist
                  `((staff-staff-spacing . ,(ly:make-unpure-pure-container (lambda (grob) 'unpure) (lambda (grob start end) 'pure)))
                    ,(line-meta 'pure)))))
      (t (ly:get-spacing-spec odd-staff s1) (ly:get-spacing-spec odd-staff s2) count)
      (t (ly:get-spacing-spec bare s1) (ly:get-spacing-spec bare bare-line) (ly:get-spacing-spec bare-line bare) (ly:get-spacing-spec bare bare-up))
      (t (ly:get-spacing-spec bare-up bare) (ly:get-spacing-spec bare-line bare-line) (ly:get-spacing-spec bare-up bare-line))
      ;; A staff-affinity that is a number, but no direction, makes a line
      ;; that is centered.
      (t (ly:get-spacing-spec s1 real-affinity) (ly:get-spacing-spec real-affinity s1) (ly:get-spacing-spec real-affinity down))
      (t (ly:get-spacing-spec symbol-affinity s1) (ly:get-spacing-spec false-affinity s1) (ly:get-spacing-spec s1 symbol-affinity))
      (t (ly:get-spacing-spec pure s1) (ly:get-spacing-spec s1 pure))
      (for-each ly:grob-suicide! (list odd-staff bare bare-line bare-up real-affinity symbol-affinity false-affinity pure)))

    ;; ---- dead grobs and wrong arguments ----
    (ly:grob-suicide! s2)
    (ly:grob-suicide! down2)
    (t (ly:get-spacing-spec s2 s1) (ly:get-spacing-spec s1 s2) (ly:get-spacing-spec down2 s1) (ly:get-spacing-spec up down2))
    (t (try (lambda () (ly:get-spacing-spec 1 s1))) (try (lambda () (ly:get-spacing-spec s1 'x))) (try (lambda () (ly:get-spacing-spec #f #f))))
    (for-each ly:grob-suicide! all))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory spacing-tests)
