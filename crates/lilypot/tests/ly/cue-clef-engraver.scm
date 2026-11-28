;;; Cue_clef_engraver: when cue clefs and the clefs ending a cue are made,
;;; and what they are told.
;;;
;;; The clef modifier of a transposed clef needs
;;; Side_position_interface::add_support, which is layout code; clefs with
;;; a transposition are not covered here.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(ly:set-option 'warning-as-error #t)

(define (note) (make-music 'NoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch 0 0)))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))
(define (unset-in context sym) (context-spec-music (make-property-unset sym) context))

(define (clef-properties grob)
  (map (lambda (sym) (show (ly:grob-property grob sym)))
       '(glyph staff-position non-default break-visibility)))

(define (report tag grob source)
  (if (not (memq (grob::name grob) '(PaperColumn NonMusicalPaperColumn)))
      (t tag (grob::name grob) (and source (translator-string source)) (clef-properties grob))))

(define (step-engraver context)
  (make-engraver
   ((start-translation-timestep engraver)
    (t 'moment (show (ly:context-current-moment context))))))

(define (run-clefs music)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,step-engraver ,(recording-engraver report))
                  (Staff Cue_clef_engraver)))
   music)
  (newline))

(t (translator-summary 'Cue_clef_engraver))

;; No cue clef: nothing.
(run-clefs (seq (note) (note)))

;; A cue clef: non-default where it starts, then the default one in every
;; step where a break is allowed; when the cue ends, the clef of the staff
;; comes back as CueEndClef.
(run-clefs (seq (note)
                (make-cue-clef-set "bass") (note)
                (note)
                (make-cue-clef-unset) (note)
                (note)))

;; Where a break is forbidden only the changes appear.
(run-clefs (seq (set-in 'Score 'forbidBreak #t) (note)
                (make-cue-clef-set "alto") (note)
                (note)
                (make-cue-clef-set "tenor") (note)
                (set-in 'Score 'forceBreak #t) (note)
                (unset-in 'Score 'forceBreak) (make-cue-clef-unset) (note)
                (note)))

;; A position alone, or a transposition of zero alone, is a change: without
;; glyph it makes the clef that ends a cue.
(run-clefs (seq (set-in 'Score 'forbidBreak #t) (note)
                (set-in 'Staff 'cueClefPosition 3) (note)
                (set-in 'Staff 'cueClefTransposition 0) (note)
                (set-in 'Staff 'cueClefGlyph "clefs.percussion") (note)
                (set-in 'Staff 'cueClefTransposition '()) (note)
                (note)))

;; The clef ending a cue takes the position of the staff's clef, if it is a
;; number; the visibility of changed clefs must be a vector to be passed on.
(run-clefs (seq (set-in 'Score 'forbidBreak #t)
                (set-in 'Score 'explicitCueClefVisibility end-of-line-visible)
                (unset-in 'Staff 'clefPosition)
                (make-cue-clef-set "bass") (note)
                (set-in 'Score 'explicitCueClefVisibility #f)
                (make-cue-clef-unset) (note)
                (make-cue-clef-set "treble") (note)))

(ly:set-option 'warning-as-error #f)
