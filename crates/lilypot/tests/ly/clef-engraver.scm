;;; Clef_engraver: when clefs are made, and what they are told.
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

;; Prints the moment of each time step, and afterwards the alterations
;; remembered in the staves and their voices: a change of clef invalidates
;; them (their alteration becomes `clef').
(define (step-engraver context)
  (make-engraver
   ((start-translation-timestep engraver)
    (t 'moment (show (ly:context-current-moment context))))
   ((stop-translation-timestep engraver)
    (for-each
     (lambda (staff)
       (t 'alterations (ly:context-property staff 'localAlterations)
          (map (lambda (voice) (ly:context-property voice 'localAlterations)) (ly:context-children staff))))
     (ly:context-children context)))))

(define (run-clefs music)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,step-engraver ,(recording-engraver report))
                  (Staff Clef_engraver)))
   music)
  (newline))

(t (translator-summary 'Clef_engraver))

;; The default clef: made in every step while breaks are allowed; a
;; change of clef makes a non-default one.
(run-clefs (seq (note) (make-clef-set "bass") (note) (note)))

;; Where a break is forbidden only changed clefs appear; forcing the break
;; brings the default one back.
(run-clefs (seq (note)
                (set-in 'Score 'forbidBreak #t) (note)
                (make-clef-set "alto") (note)
                (note)
                (set-in 'Score 'forceBreak #t) (note)))

;; forceClef is taken back by the engraver; a clef position alone, or a
;; glyph alone, is a change too.
(run-clefs (seq (set-in 'Score 'forbidBreak #t) (note)
                (set-in 'Staff 'forceClef #t) (note)
                (note)
                (set-in 'Staff 'clefPosition 2) (note)
                (set-in 'Staff 'clefGlyph "clefs.percussion") (note)
                (note)))

;; forceClef set above the staff is cleared where it is defined.
(run-clefs (seq (set-in 'Score 'forbidBreak #t) (note)
                (set-in 'Score 'forceClef #t) (note)
                (note)))

;; Without firstClef the first step has no clef to mark, but the default
;; one comes all the same if a break is allowed.
(run-clefs (seq (set-in 'Staff 'firstClef #f) (note) (note)))
(run-clefs (seq (set-in 'Staff 'firstClef #f) (set-in 'Score 'forbidBreak #t) (note) (make-clef-set "tenor") (note)))

;; The visibility of changed clefs must be a vector to be passed on.
(run-clefs (seq (set-in 'Score 'explicitClefVisibility #f) (note)
                (set-in 'Score 'explicitClefVisibility end-of-line-visible) (make-clef-set "bass") (note)))

;; No glyph: nothing to print, but the position still counts as a change,
;; and an unset position is one in every step.
(run-clefs (seq (unset-in 'Staff 'clefGlyph) (set-in 'Score 'forbidBreak #t) (note)
                (note)
                (unset-in 'Staff 'clefPosition) (note)
                (note)))

;; A transposition that is no transposition.
(run-clefs (seq (set-in 'Staff 'clefTransposition 0) (set-in 'Score 'forbidBreak #t) (note) (note)))

;; A change of clef invalidates the remembered alterations of the staff
;; and of the contexts below, except those the key signature has too.
(run-clefs (seq (set-in 'Score 'forbidBreak #t)
                (set-in 'Staff 'localAlterations '(((0 . 0) . (1 2 . 0)) (3 . 1)))
                (set-in 'Bottom 'localAlterations '(((1 . 4) . (-1/2 5 . 1/4))))
                (note)
                (set-in 'Staff 'localAlterations '(((0 . 1) . (1/2 3 . 0)) ((0 . 2) . (0 3 . 0))))
                (note)
                (make-clef-set "bass")
                (note)))

(ly:set-option 'warning-as-error #f)
