;;; Engravers from slash-repeat-engraver.cc to volta-engraver.cc:
;;; registration and descriptions, and what they do in small scores.
;;;
;;; The scores run in contexts stripped down to the engravers under test
;;; plus Scheme engravers that create the grobs they react to and record
;;; what is announced; the typesetting itself (layout) never runs.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define e4-engravers
  '(Slash_repeat_engraver Slur_engraver Spacing_engraver Span_arpeggio_engraver
    Span_bar_engraver Span_bar_stub_engraver Spanner_break_forbid_engraver
    Staff_collecting_engraver Staff_symbol_engraver Stanza_number_align_engraver
    Stanza_number_engraver Stem_engraver System_start_delimiter_engraver
    Tab_note_heads_engraver Tab_staff_symbol_engraver Text_engraver
    Text_spanner_engraver Tie_engraver Time_signature_engraver Tweak_engraver
    Vaticana_ligature_engraver Vertical_align_engraver Volta_engraver))

;; ---- registration ----
(let ((all (ly:get-all-translators)))
  (for-each
   (lambda (name)
     (let ((found (filter (lambda (tr) (eq? (ly:translator-name tr) name)) all)))
       (t name (length found))
       (for-each (lambda (tr) (t (ly:translator-description tr))) found)))
   e4-engravers))
