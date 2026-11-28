;;; Break_align_engraver: which grobs it gives a BreakAlignment as parent,
;;; and which it leaves alone.
;;;
;;; Grouping break-aligned grobs (BreakAlignGroup, LeftEdge) needs
;;; Break_alignment_interface::add_element and
;;; Axis_group_interface::add_element, which is layout code; here only
;;; grobs are made that the engraver must not group.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (t tag (grob::name grob) (and source (translator-string source))
         (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f)) (show (ly:grob-property grob 'cause)))))

;; Makes, in each time step, the grobs named by the context property
;; `keyAlterations` (misused as a mailbox): a list of
;; (grob-name . treatment).
(define (grob-maker context)
  (make-engraver
   ((process-music engraver)
    (t 'process-music (show (ly:context-current-moment context)))
    (for-each
     (lambda (entry)
       (let ((grob (ly:engraver-make-grob engraver (car entry) '())))
         (case (cdr entry)
           ((musical) (ly:grob-set-property! grob 'non-musical #f))
           ((non-musical) (ly:grob-set-property! grob 'non-musical #t))
           ((with-parent) (ly:grob-set-parent! grob X (ly:context-property context 'currentCommandColumn)))
           ((musical-parent) (ly:grob-set-parent! grob X (ly:context-property context 'currentMusicalColumn)))
           ((no-symbol) (ly:grob-set-property! grob 'non-musical #t) (ly:grob-set-property! grob 'break-align-symbol '())))))
     (let ((todo (ly:context-property context 'keyAlterations)))
       (if (pair? todo) todo '()))))))

(define layout
  (bare-layout `((Score Timing_translator ,column-engraver Break_align_engraver ,(recording-engraver report))
                 (Staff ,grob-maker))))

(define (note . dur) (make-music 'NoteEvent 'duration (apply ly:make-duration dur) 'pitch (ly:make-pitch 0 0)))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (make . grobs) (context-spec-music (make-property-set 'keyAlterations grobs) 'Staff))

(define (scenario title music)
  (t '---- title)
  (run-engravers layout music))

(ly:set-option 'warning-as-error #t)

;; BarNumber and RehearsalMark are break-alignable and not musical.
(scenario "break-alignable grobs"
          (seq (make '(BarNumber . plain)) (note 2)
               (make '(BarNumber . plain) '(RehearsalMark . plain) '(BarNumber . plain)) (note 2)
               (make) (note 2)
               (make '(RehearsalMark . musical) '(BarNumber . with-parent)) (note 2)
               (make '(RehearsalMark . musical) '(BarNumber . plain) '(BarNumber . musical-parent)) (note 2)
               ;; non-musical is inherited from the parent
               (make '(TextScript . plain) '(MetronomeMark . plain) '(MetronomeMark . non-musical)) (note 2)))

;; BarLine, Clef and BreathingSign are break-aligned.
(scenario "break-aligned grobs that are not grouped"
          (seq (make '(BarLine . with-parent) '(Clef . musical-parent)) (note 2)
               (make '(BarLine . musical) '(BreathingSign . musical)) (note 2)
               (make '(Clef . no-symbol) '(BarNumber . plain)) (note 2)))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
