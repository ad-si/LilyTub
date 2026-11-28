;;; Beam_collision_engraver: which grobs it records as covered by which
;;; beam.
;;;
;;; The grobs come from Scheme engravers that build by hand what the
;;; engraver looks at: a vertical alignment with one axis group per staff,
;;; and in each voice a beam with stems, note heads and other grobs.  Voice
;;; "two" wants collisions in its own voice only; voice "three" is in the
;;; second staff, has a stem in the first staff, and restricts the kinds of
;;; grobs it cares about.
;;; Without Paper_column_engraver all columns have rank 0, so everything
;;; happens "at the same time"; the selection by column rank is not
;;; exercised.  There are fewer than 24 covered grobs: for longer ranges
;;; the order std::sort leaves grobs of equal rank in depends on the C++
;;; library.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (report tag grob source) #f)

(define alignment #f)
;; Alist from Staff context to its VerticalAxisGroup.
(define axis-groups '())
;; Alists from grob to a readable label, and from label to beam.
(define labels '())
(define beams '())

(define (label! grob label)
  (set! labels (acons grob label labels))
  grob)

(define (alignment-maker context)
  (make-engraver
   ((initialize engraver)
    (set! alignment (ly:engraver-make-grob engraver 'VerticalAlignment '())))))

(define (axis-group-maker context)
  (make-engraver
   ((initialize engraver)
    (let ((group (ly:engraver-make-grob engraver 'VerticalAxisGroup '())))
      (ly:grob-set-parent! group Y alignment)
      (ly:pointer-group-interface::add-grob alignment 'elements group)
      (set! axis-groups (acons context group axis-groups))))))

;; In the first time step, makes the grobs of the voice named by the
;; context id.
(define (voice-grob-maker context)
  (let ((done #f))
    (make-engraver
     ((process-music engraver)
      (if (not done)
          (let* ((id (ly:context-id context))
                 (staff-group (assq-ref axis-groups (ly:context-parent context)))
                 (column (ly:context-property context 'currentMusicalColumn))
                 (make (lambda (name group)
                         (let ((grob (label! (ly:engraver-make-grob engraver name '()) (list id name))))
                           (if group (ly:grob-set-parent! grob Y group))
                           (if (ly:item? grob) (ly:grob-set-parent! grob X column))
                           grob)))
                 (beam (make 'Beam staff-group))
                 (beamed-stems '())
                 (beamed-stem (lambda (group)
                                (let ((stem (make 'Stem group)))
                                  (ly:grob-set-object! stem 'beam beam)
                                  (set! beamed-stems (append beamed-stems (list stem)))
                                  stem)))
                 (head-on (lambda (stem)
                            (let ((head (make 'NoteHead staff-group)))
                              (if stem (ly:grob-set-object! head 'stem stem))
                              head))))
            (set! done #t)
            (set! beams (acons id beam beams))
            (ly:spanner-set-bound! beam LEFT column)
            (ly:spanner-set-bound! beam RIGHT column)
            (cond
             ((equal? id "one")
              (let ((stem (beamed-stem staff-group)))
                (beamed-stem staff-group)
                (head-on stem)
                (head-on (make 'Stem staff-group))
                (make 'Flag staff-group)
                (make 'Accidental staff-group)
                (make 'Clef staff-group)
                ;; not acknowledged
                (make 'Rest staff-group)
                (make 'AccidentalSuggestion staff-group)))
             ((equal? id "two")
              (ly:grob-set-property! beam 'collision-voice-only #t)
              (let ((stem (beamed-stem staff-group)))
                (beamed-stem staff-group)
                (head-on stem)
                (head-on #f)
                (make 'KeySignature staff-group)
                (make 'TimeSignature staff-group)))
             ((equal? id "three")
              (ly:grob-set-property! beam 'collision-interfaces
                                     '(note-head-interface clef-modifier-interface inline-accidental-interface key-signature-interface))
              ;; one stem in the other staff: the beam spans both staves
              (let ((stem (beamed-stem staff-group))
                    (other-group (cdr (last axis-groups))))
                (beamed-stem other-group)
                (head-on stem)
                (make 'ClefModifier staff-group)
                (make 'AccidentalCautionary staff-group)
                ;; outside of the alignment
                (make 'NoteHead #f))))
            ;; Beam.normal-stems is normally computed from Beam.stems
            ;; (Beam::calc_normal_stems, layout code).
            (ly:grob-set-object! beam 'normal-stems (ly:grob-list->grob-array beamed-stems))))))))

(define layout
  (bare-layout `((Score Timing_translator ,column-engraver ,alignment-maker Beam_collision_engraver ,(recording-engraver report))
                 (Staff ,axis-group-maker)
                 (Voice ,voice-grob-maker))))

(define (note . dur) (make-music 'NoteEvent 'duration (apply ly:make-duration dur) 'pitch (ly:make-pitch 0 0)))
(define (sim . ms) (make-music 'SimultaneousMusic 'elements ms))
(define (voice id music) (context-spec-music music 'Voice id))
(define (new-staff music) (make-music 'ContextSpeccedMusic 'create-new #t 'context-type 'Staff 'property-operations '() 'element music))

(ly:set-option 'warning-as-error #t)

(run-engravers layout
               (sim (new-staff (sim (voice "one" (note 0)) (voice "two" (note 0))))
                    (new-staff (voice "three" (note 0)))))

(t 'axis-groups (length axis-groups) (map grob::name (ly:grob-array->list (ly:grob-object alignment 'elements))))
(for-each
 (lambda (id)
   (let* ((beam (assoc-ref beams id))
          (covered (ly:grob-object beam 'covered-grobs #f)))
     (t 'beam id)
     (for-each (lambda (grob) (t 'covers (assq-ref labels grob)))
               (if covered (ly:grob-array->list covered) '()))))
 '("one" "two" "three"))

;; Without any grob to cover, nothing happens.
(set! beams '())
(run-engravers (bare-layout `((Score Timing_translator ,column-engraver Beam_collision_engraver ,(recording-engraver report))))
               (note 0))
(t 'empty beams)

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
