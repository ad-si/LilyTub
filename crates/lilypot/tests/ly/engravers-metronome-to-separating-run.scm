;;; The engravers from Metronome_mark_engraver to
;;; Separating_line_group_engraver at work: small scores are translated
;;; with ly:run-translator in layouts whose contexts consist of a few
;;; engravers only, and a Scheme engraver in the Score context reports the
;;; grobs it has acknowledged and some context properties at the end of the
;;; first time step.
;;;
;;; Only the first time step is reported, and the scores avoid everything
;;; that needs layout code (Side_position_interface, Axis_group_interface,
;;; Separation_item, ...): in LilyPot a score engraver cannot finish a time
;;; step with grobs before those are ported, so errors of the run are
;;; caught and ignored.  For the same reason Paper_column_engraver is not
;;; used (System::add_column needs Axis_group_interface::add_element);
;;; where an engraver wants the current columns, a Scheme engraver makes two
;;; ordinary items (LilyPond does not survive paper columns made by a Scheme
;;; engraver) and announces them in the context properties.
;;;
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

;; ---- Repeat_acknowledge_engraver ----
(run "repeat commands"
     (seq (make-music 'VoltaRepeatEndEvent 'return-count 1)
          (make-music 'VoltaRepeatStartEvent 'repeat-count 2)
          (make-music 'VoltaRepeatStartEvent 'repeat-count 3)
          (skip))
     (score "Repeat_acknowledge_engraver" recorder) (staff) (voice))

(run "repeat commands: trivial"
     (seq (make-music 'VoltaRepeatEndEvent 'return-count -1)
          (make-music 'VoltaRepeatStartEvent 'repeat-count 0)
          (skip))
     (score "Repeat_acknowledge_engraver" recorder) (staff) (voice))

;; ---- Rest_engraver, Note_spacing_engraver ----
(run "rest"
     (seq (make-music 'RestEvent 'duration quarter 'pitch (ly:make-pitch 0 4 0)))
     (score recorder) (staff) (voice "Rest_engraver" "Note_spacing_engraver"))

(run "rest: no pitch"
     (seq (make-music 'RestEvent 'duration quarter))
     (score recorder) (staff) (voice "Rest_engraver"))

;; ---- Pitch_squash_engraver ----
(run "squashed pitch"
     (seq (note 3))
     (score recorder) (staff) (with-mods (voice "Note_heads_engraver" "Pitch_squash_engraver") '(assign squashedPosition 0)))

(run "pitch not squashed"
     (seq (note 3))
     (score recorder) (staff) (voice "Note_heads_engraver" "Pitch_squash_engraver"))

;; ---- Note_name_engraver ----
(run "note names"
     (seq (chord (note 0) (note 2) (note 4)))
     (score recorder) (staff)
     (with-mods (voice "Note_name_engraver") (list 'assign 'noteNameFunction note-name-markup)))

(run "note names: separator"
     (seq (chord (note 0) (note 2)))
     (score recorder) (staff)
     (with-mods (voice "Note_name_engraver") (list 'assign 'noteNameFunction note-name-markup) '(assign noteNameSeparator "/")))

;; ---- Script_engraver ----
(run "scripts"
     (seq (chord (make-music 'ArticulationEvent 'articulation-type 'accent)
                 (make-music 'ArticulationEvent 'articulation-type 'staccato 'direction DOWN)
                 (make-music 'ArticulationEvent 'articulation-type 'fermata 'direction CENTER)
                 ;; A double articulation is discarded.
                 (make-music 'ArticulationEvent 'articulation-type 'accent 'direction UP))
          (skip))
     (score recorder) (staff) (voice "Script_engraver"))

;; ---- New_fingering_engraver: harmonics ----
(run "harmonic"
     (seq (note 1 'articulations (list (make-music 'HarmonicEvent))))
     (score recorder) (staff) (voice "Note_heads_engraver" "New_fingering_engraver"))

;; ---- Parenthesis_engraver ----
(run "parentheses"
     (seq (note 1))
     (score recorder) (staff)
     (with-mods (voice "Note_heads_engraver" "Parenthesis_engraver")
                '(push NoteHead #t parenthesized) '(push NoteHead 2 font-size)))

(run "parentheses: group"
     (seq (chord (note 1) (note 3)))
     (score recorder) (staff)
     (with-mods (voice "Note_heads_engraver" "Parenthesis_engraver")
                '(push NoteHead #t parenthesized) '(push NoteHead group parenthesis-id) '(push NoteHead 1 font-size)))

;; ---- Repeat_tie_engraver ----
(run "repeat tie: one note of a chord"
     (seq (chord (note 1)
                 (note 3 'articulations (list (make-music 'RepeatTieEvent 'direction UP)))))
     (score recorder) (staff) (voice "Note_heads_engraver" "Repeat_tie_engraver"))

(run "repeat tie: chord"
     (seq (chord (note 1) (note 3) (make-music 'RepeatTieEvent)))
     (score recorder) (staff) (voice "Note_heads_engraver" "Repeat_tie_engraver"))

;; ---- Metronome_mark_engraver ----
(run "metronome mark"
     (seq (make-music 'TempoChangeEvent 'tempo-unit quarter 'metronome-count 60)
          (skip))
     (score "Metronome_mark_engraver" recorder) (staff) (voice))

;; ---- Ottava_spanner_engraver ----
(run "ottava"
     (seq (make-music 'OttavaEvent 'ottava-number 1)
          (skip))
     (score columns recorder) (staff "Ottava_spanner_engraver") (voice))

(run "ottava: down, given text"
     (seq (make-music 'OttavaEvent 'ottava-number -2)
          (skip))
     (score columns recorder)
     (with-mods (staff "Ottava_spanner_engraver") '(assign ottavation "bassa"))
     (voice))

;; ---- Percent_repeat_engraver ----
(run "percent repeat"
     (seq (make-music 'PercentEvent 'length (ly:make-moment 1))
          (skip))
     (score columns recorder) (staff) (voice "Percent_repeat_engraver"))

;; ---- Piano_pedal_engraver ----
(run "pedal: text"
     (seq (make-music 'SustainEvent 'span-direction START)
          (skip))
     (score recorder) (staff "Piano_pedal_engraver") (voice))

(run "pedal: bracket"
     (seq (make-music 'SostenutoEvent 'span-direction START)
          (skip))
     (score columns recorder)
     (with-mods (staff "Piano_pedal_engraver") '(assign pedalSostenutoStyle bracket))
     (voice))

(run "pedal: mixed"
     (seq (make-music 'SustainEvent 'span-direction START)
          (skip))
     (score columns recorder)
     (with-mods (staff "Piano_pedal_engraver") '(assign pedalSustainStyle mixed))
     (voice))

;; ---- Phrasing_slur_engraver ----
;; LilyPond, which gets to the end of the score, complains there.
(ly:expect-warning "unterminated phrasing slur")
(ly:expect-warning "unterminated phrasing slur")
(run "phrasing slur"
     (seq (chord (make-music 'PhrasingSlurEvent 'span-direction START 'direction DOWN 'spanner-id "a")
                 (make-music 'PhrasingSlurEvent 'span-direction START 'spanner-id "b")
                 ;; A second start with the same id and no direction adds nothing.
                 (make-music 'PhrasingSlurEvent 'span-direction START 'spanner-id "a")
                 ;; A start with a direction replaces one without.
                 (make-music 'PhrasingSlurEvent 'span-direction START 'direction UP 'spanner-id "b"))
          (skip))
     (score recorder) (staff) (voice "Phrasing_slur_engraver"))

;; ---- Part_combine_engraver ----
(run "part combine text"
     (seq (chord (make-music 'PartCombineEvent 'part-combine-status 'solo2) (note 2)))
     (score recorder) (staff) (voice "Part_combine_engraver"))

(run "part combine text: waiting for a note"
     (seq (chord (make-music 'PartCombineEvent 'part-combine-status 'unisono)) (skip))
     (score recorder) (staff) (voice "Part_combine_engraver"))

(ly:set-option 'warning-as-error #f)
