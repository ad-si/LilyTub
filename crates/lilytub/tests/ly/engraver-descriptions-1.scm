;;; The registration of the engravers of lily/accidental-engraver.cc to
;;; lily/dynamic-engraver.cc: name, documentation, grobs created, events
;;; accepted, properties read and written.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(for-each
 (lambda (name)
   (if (translator-creator name)
       (for-each (lambda (x) (write x) (newline)) (translator-summary name))
       (t name 'missing))
   (newline))
 '(Accidental_engraver
   Ambitus_engraver
   Arpeggio_engraver
   Axis_group_engraver
   Balloon_engraver
   Bar_engraver
   Bar_number_engraver
   Beam_collision_engraver
   Break_align_engraver
   Caesura_engraver
   Clef_engraver
   Cluster_spanner_engraver
   Collision_engraver
   Completion_heads_engraver
   Completion_rest_engraver
   Concurrent_hairpin_engraver
   Cue_clef_engraver
   Dots_engraver
   Double_percent_repeat_engraver
   Drum_notes_engraver
   Dynamic_align_engraver
   Dynamic_engraver))
