;;; Paper_column_engraver at work; see
;;; engravers-metronome-to-separating-run.scm.  This needs
;;; Axis_group_interface::add_element (through System::add_column and the
;;; score engraver's typeset_all) and belongs to tests/ly once that is
;;; ported.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define default-layout
  (if (defined? '$defaultlayout)
      (module-ref (current-module) '$defaultlayout)
      ;; LilyPot's --lilypot-load does not process a LilyPond file, so the
      ;; init file has not been read yet.
      (begin
        (ly:parse-init "declarations-init.ly")
        (cdddr (assq '$defaultlayout (@@ (lily) lilypond-declarations))))))

(define (show v)
  (cond ((ly:grob? v) (list 'grob (grob::name v)))
        ((ly:stream-event? v) (list 'event (car (ly:event-property v 'class))))
        ((ly:grob-array? v) (cons 'array (map show (ly:grob-array->list v))))
        ((ly:context? v) (list 'context (ly:context-name v)))
        ((procedure? v) 'procedure)
        ((ly:unpure-pure-container? v) 'unpure-pure-container)
        ((ly:stencil? v) 'stencil)
        ((and (pair? v) (markup? v) (not (string? v))) (list 'markup (markup->string v)))
        ((pair? v) (cons (show (car v)) (show (cdr v))))
        (else v)))

(define grob-properties
  '(staff-position text direction style script-priority spanner-id font-size non-musical avoid-slur
    side-relative-direction bracket-flare measure-count alteration when rhythmic-location measure-length
    line-break-permission page-break-permission page-turn-permission line-break-penalty page-break-penalty
    page-turn-penalty labels script-stencil padding quantize-position toward-stem-shift
    toward-stem-shift-in-column skyline-horizontal-padding parenthesized parenthesis-id))

(define grob-objects
  '(elements sticky-host note-head ties left-items right-items side-support-elements pedal-text
    direction-source break-alignment spacing-wishes))

(define (describe grob source)
  (t (grob::name grob)
     (cond ((ly:spanner? grob) 'spanner) ((ly:item? grob) 'item) (else 'other))
     source
     (show (ly:grob-property-data grob 'cause))
     (show (ly:grob-parent grob X #f))
     (show (ly:grob-parent grob Y #f)))
  (t '--
     (filter-map (lambda (p)
                   (let ((v (ly:grob-property-data grob p)))
                     (and (not (null? v)) (cons p (show v)))))
                 grob-properties)
     (filter-map (lambda (p)
                   (let ((v (ly:grob-object grob p #f)))
                     (and v (cons p (show v)))))
                 grob-objects))
  (if (ly:spanner? grob)
      (t '-- 'bounds (show (ly:spanner-bound grob LEFT #f)) (show (ly:spanner-bound grob RIGHT #f)))))

(define context-properties
  '(currentCommandColumn currentMusicalColumn forbidBreak forceBreak repeatCommands middleCOffset
    middleCPosition ottavaStartNow slurMelismaBusy hasStaffSpacing))

;; The recording engraver: reports at the end of the first time step.
(define (recorder context)
  (let ((grobs '())
        (active #t))
    (make-engraver
     (acknowledgers
      ((grob-interface engraver grob source)
       (if active (set! grobs (cons (cons grob source) grobs)))))
     (end-acknowledgers
      ((grob-interface engraver grob source)
       (if active (t 'end (grob::name grob) source))))
     ((stop-translation-timestep engraver)
      (if active
          (begin
            (set! active #f)
            (for-each (lambda (g) (describe (car g) (cdr g))) (reverse grobs))
            (let report ((c context))
              (t 'context (ly:context-name c)
                 (filter-map (lambda (p)
                               (let ((v (ly:context-property c p)))
                                 (and (not (null? v)) (cons p (show v)))))
                             context-properties))
              (for-each report (ly:context-children c)))))))))

;; Stands in for Paper_column_engraver: makes two items to serve as the
;; columns of the first time step.
(define (columns context)
  (let ((done #f))
    (make-engraver
     ;; Like Paper_column_engraver: the context does not exist yet when
     ;; the first time step starts.
     ((pre-process-music engraver)
      (if (not done)
          (begin
            (set! done #t)
            (ly:context-set-property! context 'currentCommandColumn
                                      (ly:engraver-make-grob engraver 'BarLine '()))
            (ly:context-set-property! context 'currentMusicalColumn
                                      (ly:engraver-make-grob engraver 'NoteColumn '()))))))))

;; A copy of the default layout in which the contexts named in SPECS, lists
;; (name translators mods), have just the given translators.
(define (make-layout specs)
  (let ((layout (ly:output-def-clone default-layout)))
    (for-each
     (lambda (spec)
       (let* ((name (car spec))
              (def (ly:output-def-lookup layout name))
              (old (ly:context-def-lookup def 'consists))
              (mod (ly:make-context-mod
                    (append (map (lambda (x) (list 'remove x)) old)
                            (map (lambda (x) (list 'consists x)) (cadr spec))
                            (caddr spec)))))
         (ly:output-def-set-variable! layout name (ly:context-def-modify def mod))))
     specs)
    layout))

(define (run title music score staff voice)
  (t 'scenario title)
  (let ((layout (make-layout (list score staff voice))))
    (catch #t
           ;; ly:run-translator without its progress message.
           (lambda ()
             (let ((global (ly:make-global-context layout)))
               (ly:make-global-translator global)
               (ly:interpret-music-expression music global)))
           (lambda args #f))))

(define (score . translators) (list 'Score translators '()))
(define (staff . translators) (list 'Staff translators '()))
(define (voice . translators) (list 'Voice translators '()))
(define (with-mods spec . mods) (list (car spec) (cadr spec) mods))

(define quarter (ly:make-duration 2))
(define (note step . properties)
  (apply make-music 'NoteEvent 'pitch (ly:make-pitch 0 step 0) 'duration quarter properties))
(define (skip) (make-music 'SkipEvent 'duration quarter))
(define (chord . elements) (make-music 'EventChord 'elements elements))
(define (seq . elements) (make-music 'SequentialMusic 'elements elements))

(ly:set-option 'warning-as-error #t)

;; LilyPond crashes in a garbage collection after some of these runs (in
;; Grob_array::mark_smob; the scores have no paper columns), so it must not
;; collect.
(if (defined? 'gc-disable) (gc-disable))

;; ---- Paper_column_engraver ----
(run "paper columns"
     (seq (skip))
     (score "Timing_translator" "Paper_column_engraver" recorder) (staff) (voice))

(run "paper columns: breaks and labels"
     (seq (make-music 'PageBreakEvent 'break-permission 'force)
          (make-music 'LineBreakEvent 'break-permission 'force 'break-penalty 2)
          (make-music 'PageTurnEvent 'break-permission '())
          (make-music 'LabelEvent 'page-label 'one)
          (make-music 'LabelEvent 'page-label 'two)
          (skip))
     (score "Timing_translator" "Paper_column_engraver" recorder) (staff) (voice))

(run "paper columns: polymetric"
     (seq (skip))
     (score "Paper_column_engraver" recorder) (staff) (voice))


(ly:set-option 'warning-as-error #f)
