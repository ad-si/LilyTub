;;; Axis_group_engraver: which engraver of nested contexts is the active
;;; one, the vertical group it makes and the bounds it gets.  Adding
;;; elements is layout code (Axis_group_interface::add_element), so the only
;;; grobs acknowledged here are ones that have an axis group parent already.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))
(ly:set-option 'warning-as-error #t)

(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (skip) (make-music 'SkipEvent 'duration (ly:make-duration 2)))

;; Makes a NoteHead that claims to be in an axis group in the first step.
(define (adopted-grob-engraver context)
  (let ((done #f))
    (make-engraver
     ((process-music engraver)
      (if (not done)
          (let ((grob (ly:engraver-make-grob engraver 'NoteHead '())))
            (set! done #t)
            (ly:grob-set-object! grob 'axis-group-parent-Y (ly:context-property context 'currentMusicalColumn))))))))

;; Prints hasAxisGroup as each context sees it at the end of a time step.
(define (property-engraver context)
  (make-engraver
   ((stop-translation-timestep engraver)
    (t (ly:context-name context) 'hasAxisGroup (ly:context-property context 'hasAxisGroup 'unset)
       'here (ly:context-property context 'hasAxisGroup #:default 'unset #:search-ancestors? #f)))))

(define groups '())

(define (bounds grob)
  (list (show (ly:spanner-bound grob LEFT #f)) (show (ly:spanner-bound grob RIGHT #f))))

(define (report tag grob source)
  (if (eq? (grob::name grob) 'VerticalAxisGroup)
      (begin
        (if (eq? tag 'new) (set! groups (cons grob groups)))
        (t tag (grob::name grob) (and source (translator-string source)) (show (ly:grob-property grob 'cause))
           (bounds grob) (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f))
           (show (ly:grob-object grob 'elements #f))))
      (if (eq? (grob::name grob) 'NoteHead)
          (t tag (grob::name grob) (show (ly:grob-parent grob Y #f))))))

(define (run staff voice music)
  (set! groups '())
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,property-engraver ,(recording-engraver report))
                  (Staff ,property-engraver ,@staff)
                  (Voice ,property-engraver ,@voice)))
   music)
  (for-each (lambda (grob) (t 'final (grob::name grob) (bounds grob) (show (ly:grob-object grob 'elements #f))
                              (eq? (ly:spanner-bound grob LEFT) (ly:spanner-bound grob RIGHT))))
            (reverse groups))
  (newline))

(t (translator-summary 'Axis_group_engraver))

(run '() '() (seq (skip) (skip)))
(run '(Axis_group_engraver) '() (seq (skip) (skip)))
(run '() '(Axis_group_engraver) (seq (skip) (skip)))
;; The outer engraver is initialized first and claims the group.
(run '(Axis_group_engraver) '(Axis_group_engraver) (seq (skip) (skip)))
;; It must be last, wherever it is named.
(run `(Axis_group_engraver ,adopted-grob-engraver) '() (seq (skip) (skip)))
(run '(Axis_group_engraver) `(,adopted-grob-engraver) (seq (skip)))
;; Two staves, one after the other and at the same time.
(run '(Axis_group_engraver) '()
     (seq (context-spec-music (skip) 'Staff "a") (context-spec-music (skip) 'Staff "b")))
(run '(Axis_group_engraver) '()
     (make-music 'SimultaneousMusic 'elements
                 (list (context-spec-music (seq (skip) (skip)) 'Staff "a") (context-spec-music (skip) 'Staff "b"))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
