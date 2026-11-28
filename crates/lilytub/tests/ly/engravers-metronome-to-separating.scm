;;; The engravers from Metronome_mark_engraver to
;;; Separating_line_group_engraver (in the order of upstream's file names):
;;; registration and documentation.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define names
  '(Metronome_mark_engraver
    Multi_measure_rest_engraver
    New_fingering_engraver
    Non_musical_script_column_engraver
    Note_head_line_engraver
    Note_name_engraver
    Note_spacing_engraver
    Ottava_spanner_engraver
    Page_turn_engraver
    Paper_column_engraver
    Parenthesis_engraver
    Part_combine_engraver
    Percent_repeat_engraver
    Phrasing_slur_engraver
    Piano_pedal_align_engraver
    Piano_pedal_engraver
    Pitch_squash_engraver
    Pitched_trill_engraver
    Pure_from_neighbor_engraver
    Repeat_acknowledge_engraver
    Repeat_tie_engraver
    Rest_collision_engraver
    Rest_engraver
    Rhythmic_column_engraver
    Script_column_engraver
    Script_engraver
    Script_row_engraver
    Separating_line_group_engraver))

(let ((all (ly:get-all-translators)))
  (for-each
   (lambda (name)
     (let ((found (filter (lambda (tr) (eq? (ly:translator-name tr) name)) all)))
       (t name (length found))
       (if (pair? found)
           (let ((tr (car found)))
             (t (procedure? tr) (ly:translator-description tr))))))
   names))
