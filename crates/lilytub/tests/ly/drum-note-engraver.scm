;;; Drum_notes_engraver: note heads placed and styled by the drum style
;;; table.
;;;
;;; A drum with a percussion sign gets a Script, made by
;;; make_script_from_event (lily/script-engraver.cc) and attached with
;;; Side_position_interface::add_support; neither is ported yet, so only
;;; drums without sign appear here.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (drum dur type) (make-music 'NoteEvent 'duration dur 'drum-type type))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define q (ly:make-duration 2))

(define (now context) (show (ly:context-current-moment context)))

(define (report tag grob source)
  (if (and (eq? tag 'step) (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn))))
      (t 'step (grob::name grob)
         (ly:event-property (ly:grob-property grob 'cause) 'drum-type)
         'staff-position (ly:grob-property grob 'staff-position)
         'style (ly:grob-property-data grob 'style)
         'parents (show (ly:grob-parent grob X #f)) (show (ly:grob-parent grob Y #f)))))

(define (run title music)
  (t title)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,(recording-engraver report))
                  (Voice Drum_notes_engraver)))
   music))

(ly:set-option 'warning-as-error #t)

(t (translator-summary 'Drum_notes_engraver))

;; The entries used below; the table is hashed by identity.
(t (map (lambda (type) (hashq-ref drums-style type)) '(bassdrum snare hihat lowtom ridecymbal)))

(run "the table of the layout" (seq (drum q 'snare) (drum q 'hihat)))
(run "the standard table"
     (seq (set-in 'Voice 'drumStyleTable drums-style)
          (drum q 'bassdrum) (drum q 'snare) (drum q 'hihat) (drum q 'lowtom) (drum q 'ridecymbal) (drum q 'nosuchdrum)
          (make-event-chord (list (drum q 'bassdrum) (drum q 'hihat)))))
(run "odd entries"
     (seq (set-in 'Voice 'drumStyleTable
                  (alist->hash-table '((a "no symbol" #f 2) (b cross #f 1.5) (c () #f 2/2) (d harmonic #f -4 extra) (e . 5))))
          (drum q 'a) (drum q 'b) (drum q 'c) (drum q 'd) (drum q 'e)))
(run "an empty table" (seq (set-in 'Voice 'drumStyleTable (make-hash-table)) (drum q 'snare)))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
