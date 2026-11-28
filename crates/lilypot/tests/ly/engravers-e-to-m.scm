;;; Engravers from Episema_engraver to Mensural_ligature_engraver
;;; (alphabetically): their descriptions, and what those of them do that
;;; can run without layout code.
;;;
;;; Each run interprets a small score, made with make-music, in a layout
;;; whose contexts are reduced to the engravers under test.  Two Scheme
;;; engravers in Score stand in for what the reduced contexts lack: one
;;; makes the paper columns of each time step, as Paper_column_engraver
;;; does, the other one records every grob that is announced and ended,
;;; gives it the system as Y parent (so that the score engraver need not
;;; call Axis_group_interface::add_element) and prints selected context
;;; properties at the end of each time step.  At the end of a run all grobs
;;; are printed with their bounds, X parents, properties and objects.
;;;
;;; LilyPond loads this file while it parses a score, where the default
;;; layout is defined.  LilyPot loads it outside of any score, so the
;;; definitions of the init files are fetched first.

(if (not (defined? '$defaultlayout))
    (begin (ly:parse-init "declarations-init.ly") (session-replay)))

(define (t . xs)
  (for-each (lambda (x) (display x) (display " ")) xs)
  (newline)
  (force-output))

;; ---- descriptions ----

(define translators-under-test
  '(Episema_engraver Extender_engraver Figured_bass_engraver Figured_bass_position_engraver
    Fingering_column_engraver Fingering_engraver Font_size_engraver Footnote_engraver
    Forbid_line_break_engraver Fretboard_engraver Grace_engraver Grace_spacing_engraver
    Grid_line_span_engraver Grid_point_engraver Grob_pq_engraver Horizontal_bracket_engraver
    Hyphen_engraver Instrument_name_engraver Instrument_switch_engraver Jump_engraver
    Keep_alive_together_engraver Key_engraver Kievan_ligature_engraver Laissez_vibrer_engraver
    Ledger_line_engraver Ligature_bracket_engraver Lyric_engraver Mark_engraver Melody_engraver
    Mensural_ligature_engraver))

(let ((all (ly:get-all-translators)))
  (for-each
   (lambda (name)
     (let ((tr (find (lambda (t) (eq? (ly:translator-name t) name)) all)))
       (write name)
       (newline)
       (if tr
           (for-each (lambda (entry) (display "  ") (write entry) (newline)) (ly:translator-description tr))
           (begin (display "  MISSING") (newline)))))
   translators-under-test))

;; ---- runs ----

(define grobs '())
(define (grob-index g)
  (let ((found (assq g grobs)))
    (if found
        (cdr found)
        (let ((i (length grobs)))
          (set! grobs (cons (cons g i) grobs))
          i))))
;; A dead grob has no name.
(define (grob-name g) (assq-ref (ly:grob-property-data g 'meta) 'name))

(define (show v)
  (cond ((ly:grob? v) (format #f "~a#~a" (grob-name v) (grob-index v)))
        ((ly:stream-event? v) (format #f "<~a>" (car (ly:event-property v 'class))))
        ((ly:music? v) (format #f "<music ~a>" (ly:music-property v 'name)))
        ((ly:grob-array? v) (map show (ly:grob-array->list v)))
        ((ly:moment? v) (format #f "~a" v))
        ((ly:pitch? v) (format #f "~a" v))
        ((ly:context? v) (format #f "<~a>" (ly:context-name v)))
        ((procedure? v) (format #f "<~a>" (procedure-name v)))
        ((pair? v) (cons (show (car v)) (show (cdr v))))
        ((vector? v) (list->vector (map show (vector->list v))))
        ((and (number? v) (inexact? v)) (/ (round (* v 1e6)) 1e6))
        (else v)))

(define watched-properties
  '(text long-text direction font-size self-alignment-X auto-generated alteration-alist c0-position non-default
    break-visibility footnote-music dot-placement-list begin-of-line-visible minimum-length))
(define watched-objects
  '(heads next note-head ties columns side-support-elements sticky-host grace-spacing note-heads keep-alive-with
    make-dead-when))

(define (describe g)
  (t " " (show g)
     (if (ly:spanner? g) (list 'bounds (show (ly:spanner-bound g LEFT)) (show (ly:spanner-bound g RIGHT))) "")
     (list 'X (show (ly:grob-parent g X #f)))
     (filter-map (lambda (p)
                   (let ((v (ly:grob-property-data g p)))
                     (and (not (null? v)) (cons p (show v)))))
                 watched-properties)
     (filter-map (lambda (p)
                   (let ((v (ly:grob-object g p #f)))
                     (and v (cons p (show v)))))
                 watched-objects)))

;; The columns are not printed themselves; they get their number when they
;; first show up as a bound or a parent.
(define (column? g) (memq (grob-name g) '(NonMusicalPaperColumn PaperColumn)))

;; As Paper_column_engraver: new columns before the music of a time step
;; is processed.
(define (column-engraver context)
  (make-engraver
   ((pre-process-music engraver)
    (ly:context-set-property! context 'currentCommandColumn (ly:engraver-make-grob engraver 'NonMusicalPaperColumn '()))
    (ly:context-set-property! context 'currentMusicalColumn (ly:engraver-make-grob engraver 'PaperColumn '())))))

;; Context properties to print at the end of each time step, for every
;; context that defines them itself.
(define watched-context-properties '())

(define (context-properties ctx)
  (append
   (filter-map (lambda (sym)
                 (let ((v (ly:context-property ctx sym #:default 'unset #:search-ancestors? #f)))
                   (and (not (eq? v 'unset)) (list (ly:context-name ctx) sym (show v)))))
               watched-context-properties)
   (append-map context-properties (ly:context-children ctx))))

(define (recording-engraver context)
  (make-engraver
   (acknowledgers
    ((grob-interface engraver grob source)
     (if (not (ly:grob-parent grob Y #f))
         (ly:grob-set-parent! grob Y (ly:context-property context 'rootSystem)))
     (if (not (column? grob))
         (t "ack" (show grob) (show (ly:grob-property-data grob 'cause)) (object->string source)
            (show (ly:translator-context source))))))
   (end-acknowledgers
    ((grob-interface engraver grob source)
     (t "end" (show grob))))
   ((stop-translation-timestep engraver)
    (t "step" (show (ly:context-current-moment context)) (context-properties context))
    ;; As Paper_column_engraver.
    (ly:context-unset-property context 'forbidBreak)
    (ly:context-unset-property context 'forceBreak))
   ((finalize engraver)
    (for-each (lambda (entry) (if (not (column? (car entry))) (describe (car entry)))) (reverse grobs))
    (set! grobs '()))))

;; Reduces the context definition `name` to the translators in `keep`,
;; adding those in `extra` (names or Scheme engravers).
(define (restrict layout name keep extra)
  (let* ((def (ly:output-def-lookup layout name))
         (drop (filter (lambda (n) (not (memq n keep))) (ly:context-def-lookup def 'consists))))
    (ly:output-def-set-variable!
     layout name
     (ly:context-def-modify def (ly:make-context-mod (append (map (lambda (n) (list 'remove n)) drop)
                                                             (map (lambda (e) (list 'consists e)) extra)))))))

;; `contexts` is a list of (context-name extra-translator ...); `watch`
;; the context properties to print.
(define (run title keep contexts watch music)
  (t "---" title)
  (set! watched-context-properties watch)
  (let ((layout (ly:output-def-clone $defaultlayout)))
    (if (not (assq 'Score contexts))
        (set! contexts (cons '(Score) contexts)))
    (for-each (lambda (c)
                (restrict layout (car c) keep
                          (append (cdr c) (if (eq? (car c) 'Score) (list column-engraver recording-engraver) '()))))
              contexts)
    ;; ly:run-translator without its progress message.
    (let ((global (ly:make-global-context layout)))
      (ly:make-global-translator global)
      (ly:interpret-music-expression music global))
    (t "done")))

;; ---- music ----

(define (dur log . dots) (ly:make-duration log (if (pair? dots) (car dots) 0)))
(define (note oct step d . arts)
  (make-music 'NoteEvent 'pitch (ly:make-pitch oct step) 'duration (dur d) 'articulations arts))
(define (skip d) (make-music 'SkipEvent 'duration (dur d)))
(define (chord . ms) (make-music 'EventChord 'elements ms))
(define (seq . ms) (make-sequential-music ms))
(define (sim . ms) (make-simultaneous-music ms))
(define (ctx type id m . ops)
  (make-music 'ContextSpeccedMusic 'context-type type 'context-id id 'create-new #t 'element m 'property-operations ops))
(define (set-property type sym val)
  (make-music 'ContextSpeccedMusic 'context-type type 'element (make-music 'PropertySet 'symbol sym 'value val)))
(define (unset-property type sym)
  (make-music 'ContextSpeccedMusic 'context-type type 'element (make-music 'PropertyUnset 'symbol sym)))
(define (lyric text d . arts) (make-music 'LyricEvent 'text text 'duration (dur d) 'articulations arts))
(define (lyricsto id m . ops)
  (apply ctx 'Lyrics ""
         (make-music 'LyricCombineMusic 'associated-context id 'associated-context-type 'Voice 'element m)
         ops))
(define (key oct step)
  (let ((tonic (ly:make-pitch oct step)))
    (make-music 'KeyChangeEvent 'tonic tonic 'pitch-alist (ly:transpose-key-alist major tonic))))
(define (span class dir) (make-music class 'span-direction dir))

(ly:set-option 'warning-as-error #t)

;; Lyric_engraver, Hyphen_engraver, Extender_engraver; Grob_pq_engraver
;; tells them the note heads.
(define lyric-engravers '(Note_heads_engraver Grob_pq_engraver Lyric_engraver Hyphen_engraver Extender_engraver))
(define lyric-contexts '((Staff) (Voice) (Lyrics)))

(run "lyrics: hyphen and extender" lyric-engravers lyric-contexts '(busyGrobs)
     (sim (ctx 'Staff "" (ctx 'Voice "v" (seq (note 0 0 2) (note 0 1 2) (note 0 2 1) (note 1 3 2))))
          (lyricsto "v" (seq (lyric "la" 2 (make-music 'HyphenEvent))
                             (lyric "lu" 2 (make-music 'ExtenderEvent))
                             (lyric "li" 2)
                             (make-music 'CompletizeExtenderEvent)))))

(run "lyrics: melisma, automatic extenders, vowel transition" lyric-engravers lyric-contexts '(melismaBusy)
     (sim (ctx 'Staff ""
               (ctx 'Voice "v"
                    (seq (note 0 0 2) (set-property 'Bottom 'melismaBusy #t) (note 0 1 2) (note 0 2 2)
                         (set-property 'Bottom 'melismaBusy #f) (note 0 3 2) (note 0 4 2) (note 0 5 2) (note 0 6 1))))
          (lyricsto "v"
                    (seq (lyric "a" 2) (lyric "b" 2) (lyric "c" 2 (make-music 'VowelTransitionEvent)) (lyric " " 2)
                         (lyric "d" 2) (lyric "e" 2)
                         (make-music 'CompletizeExtenderEvent))
                    '(assign autoExtenders #t))))

(run "lyrics: no voice, melisma alignment, extenders over rests" lyric-engravers lyric-contexts '()
     (sim (ctx 'Staff "" (ctx 'Voice "v" (seq (note 0 0 2) (skip 2) (note 0 2 2) (note 0 3 2))))
          (ctx 'Lyrics "" (seq (lyric "x" 2 (make-music 'ExtenderEvent)) (lyric "y" 1 (make-music 'HyphenEvent)) (lyric "z" 2))
               '(assign associatedVoice "v") '(assign lyricMelismaAlignment -1) '(assign extendersOverRests #t))))

(ly:expect-warning "unterminated hyphen; removing")
(ly:expect-warning "this hyphen or vowel transition was overridden by a later one")
(ly:expect-warning "hyphen or vowel transition has no syllable to attach to on its left; removing it")
(ly:expect-warning "conflict with event: `hyphen-event'")
(ly:expect-warning "discarding event: `vowel-transition-event'")
(ly:expect-warning "unterminated extender")
(run "lyrics: warnings" lyric-engravers lyric-contexts '()
     (ctx 'Lyrics ""
          (seq (chord (make-music 'HyphenEvent))
               (skip 2)
               (lyric "a" 2 (make-music 'HyphenEvent))
               (chord (make-music 'HyphenEvent) (make-music 'VowelTransitionEvent))
               (skip 2)
               (lyric "b" 2)
               (lyric "c" 2 (make-music 'HyphenEvent) (make-music 'ExtenderEvent)))
          '(assign autoExtenders #f)))
(ly:check-expected-warnings)

;; Key_engraver.
(run "keys" '(Key_engraver) '((Staff) (Voice)) '(keyAlterations lastKeyAlterations tonic)
     (ctx 'Staff ""
          (seq (key -1 1) (note 0 0 2) (note 0 1 2)
               (key -1 3) (note 0 0 2)
               (set-property 'Staff 'printKeyCancellation #f) (key 0 4) (note 0 0 2)
               (set-property 'Staff 'forbidBreak #t) (note 0 0 2)
               (key 0 0) (note 0 0 2)
               (set-property 'Staff 'keyAlterationOrder '((6 . -1/2) (3 . 1/2)))
               (make-music 'KeyChangeEvent 'tonic (ly:make-pitch 0 1)
                           'pitch-alist '((0 . 0) (1 . 0) (2 . 0) (3 . 1/2) (4 . 0) (5 . 0) (6 . -1/2) (3 . 1/2)))
               (note 0 0 2))
          '(assign explicitKeySignatureVisibility #(#t #t #f))))

(ly:expect-warning "Incomplete keyAlterationOrder for key signature")
(ly:expect-warning "conflict with event: `key-change-event'")
(ly:expect-warning "discarding event: `key-change-event'")
(run "keys: warnings" '(Key_engraver) '((Staff) (Voice)) '(keyAlterations lastKeyAlterations tonic)
     (ctx 'Staff ""
          (seq (set-property 'Staff 'keyAlterationOrder '((6 . -1/2))) (key -1 1) (note 0 0 2)
               (chord (key -1 3) (key -1 4)) (note 0 0 2))))
(ly:check-expected-warnings)

;; Mark_engraver and Jump_engraver.
(define mark-engravers '(Mark_tracking_translator Mark_engraver Jump_engraver))
(run "marks and jumps" mark-engravers '((Staff) (Voice)) '(rehearsalMark codaMarkCount segnoMarkCount)
     (ctx 'Staff ""
          (seq (make-music 'RehearsalMarkEvent) (make-music 'SegnoMarkEvent) (note 0 0 2)
               (make-music 'RehearsalMarkEvent) (make-music 'SegnoMarkEvent) (note 0 0 2)
               (make-music 'RehearsalMarkEvent 'label 7) (make-music 'CodaMarkEvent) (note 0 0 2)
               (make-music 'AdHocMarkEvent 'text "ad hoc") (make-music 'SectionLabelEvent 'text "Coda") (note 0 0 2)
               (make-music 'FineEvent) (make-music 'AdHocJumpEvent 'text "jump") (note 0 0 2)
               (make-music 'DalSegnoEvent) (make-music 'CodaMarkEvent 'label 4) (note 0 0 2)
               (make-music 'DalSegnoEvent 'alternative-number 2 'return-count 3) (make-music 'CodaMarkEvent) (note 0 0 2)
               (make-music 'DalSegnoEvent 'alternative-number 9) (note 0 0 2)
               (make-music 'FineEvent))))

(ly:expect-warning "mark label must be a markup object")
(ly:expect-warning "jump text must be a markup object")
(ly:expect-warning "jump text must be a markup object")
(ly:expect-warning "jump text must be a markup object")
(run "marks and jumps: warnings, final Fine" mark-engravers '((Staff) (Voice)) '()
     (ctx 'Staff ""
          (seq (make-music 'AdHocMarkEvent 'text 1) (make-music 'AdHocJumpEvent 'text 2) (note 0 0 2)
               (unset-property 'Score 'fineText) (unset-property 'Score 'dalSegnoTextFormatter)
               (make-music 'FineEvent) (make-music 'DalSegnoEvent) (note 0 0 2)
               (set-property 'Score 'fineText "The End") (set-property 'Score 'finalFineTextVisibility #t)
               (make-music 'FineEvent))))
(ly:check-expected-warnings)

;; Grace_engraver, Grace_spacing_engraver, Font_size_engraver.
(run "grace notes" '(Note_heads_engraver Grace_engraver Grace_spacing_engraver Font_size_engraver) '((Staff) (Voice)) '()
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (make-music 'GraceMusic 'element (seq (note 0 0 3) (note 0 1 3)))
                    (note 0 2 2)
                    (set-property 'Bottom 'fontSize -2)
                    (note 0 3 2)
                    (make-music 'GraceMusic 'element (note 0 4 4))
                    (note 0 5 2)))))

;; Laissez_vibrer_engraver.
(run "laissez vibrer" '(Note_heads_engraver Laissez_vibrer_engraver) '((Staff) (Voice)) '()
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (chord (note 0 0 2) (note 0 2 2) (make-music 'LaissezVibrerEvent))
                    (chord (note 0 0 2 (make-music 'LaissezVibrerEvent 'direction UP)) (note 0 2 2)
                           (note 0 4 2 (make-music 'LaissezVibrerEvent) (make-music 'LaissezVibrerEvent 'direction DOWN)))
                    (note 0 1 2)
                    (chord (note 0 0 2) (make-music 'LaissezVibrerEvent 'direction DOWN))))))

;; Footnote_engraver.
(ly:expect-warning "Must be footnote-event.")
(run "footnotes" '(Note_heads_engraver Footnote_engraver) '((Staff) (Voice)) '()
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (note 0 0 2)
                    (set-property 'Bottom 'instrumentCueName "cue")
                    (make-music 'ContextSpeccedMusic 'context-type 'Bottom
                                'element (make-music 'OverrideProperty 'symbol 'NoteHead 'grob-property-path '(footnote-music)
                                                     'pop-first #t 'grob-value (make-music 'SkipEvent)))
                    (note 0 1 2))
               (list 'push 'NoteHead (make-music 'FootnoteEvent 'footnote-text "text" 'text "mark") 'footnote-music))))
(ly:check-expected-warnings)

;; Instrument_switch_engraver.
(run "instrument switch" '(Instrument_switch_engraver) '((Staff) (Voice)) '()
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (note 0 0 2)
                    (set-property 'Bottom 'instrumentCueName "Flute") (note 0 0 2) (note 0 0 2)
                    (set-property 'Bottom 'instrumentCueName "Oboe") (note 0 0 2)
                    (unset-property 'Bottom 'instrumentCueName) (note 0 0 2)
                    (set-property 'Bottom 'instrumentCueName "Oboe") (note 0 0 2)))))

;; Grid_point_engraver.
(run "grid points" '() '((Staff Grid_point_engraver) (Voice)) '()
     (ctx 'Staff "" (seq (note 0 0 3) (note 0 0 3) (note 0 0 3) (note 0 0 2) (note 0 0 3)) '(assign gridInterval 1/4)))
(run "grid points: no interval" '() '((Staff Grid_point_engraver) (Voice)) '()
     (ctx 'Staff "" (seq (note 0 0 3) (note 0 0 3))))

;; Grob_pq_engraver and Forbid_line_break_engraver.
(run "busy grobs" '(Note_heads_engraver Grob_pq_engraver Forbid_line_break_engraver) '((Staff) (Voice))
     '(busyGrobs forbidBreak)
     (ctx 'Staff ""
          (sim (ctx 'Voice "one" (seq (note 1 0 1) (note 1 1 2) (note 1 2 2)))
               (ctx 'Voice "two" (seq (note 0 0 2) (note 0 1 2) (skip 2) (note 0 2 3) (note 0 3 3))))))

;; Keep_alive_together_engraver: the staves' groups come from a Scheme
;; engraver.
(define (group-engraver context)
  (let ((done #f))
    (make-engraver
     ((process-music engraver)
      (if (not done)
          (begin
            (set! done #t)
            (ly:engraver-make-grob engraver 'VerticalAxisGroup '())))))))

(define (staff layer)
  (if (eq? layer 'unset)
      (ctx 'Staff "" (note 0 0 2))
      (ctx 'Staff "" (note 0 0 2) (list 'push 'VerticalAxisGroup layer 'remove-layer))))

(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(ly:expect-warning "unknown remove-layer value `sideways'")
(run "keep alive together" '() `((Score Keep_alive_together_engraver) (Staff ,group-engraver) (Voice)) '()
     (sim (staff 'unset) (staff 1) (staff 'any) (staff 2) (staff #f) (staff 'above) (staff 1) (staff 'below) (staff 'sideways)))
(ly:check-expected-warnings)

;; Ledger_line_engraver: the staff symbol comes from a Scheme engraver,
;; which restarts it once.
(define (staff-symbol-engraver context)
  (let ((steps 0))
    (make-engraver
     ((process-music engraver)
      (set! steps (1+ steps))
      (if (memv steps '(1 2 3))
          (let ((symbol (ly:engraver-make-grob engraver 'StaffSymbol '())))
            (ly:spanner-set-bound! symbol LEFT
                                   (ly:context-property context (if (= steps 2) 'currentMusicalColumn 'currentCommandColumn)))))))))

(run "ledger lines" '(Note_heads_engraver Ledger_line_engraver) `((Staff ,staff-symbol-engraver) (Voice)) '()
     (ctx 'Staff ""
          (seq (note 0 0 2) (note 2 0 2) (note 2 1 2)
               (make-music 'ContextSpeccedMusic 'context-type 'Bottom
                           'element (make-music 'OverrideProperty 'symbol 'NoteHead 'grob-property-path '(no-ledgers)
                                                'pop-first #t 'grob-value #t))
               (note 2 2 2))))

;; Ligature_engraver, as far as it gets without heads: the ligature of the
;; Kievan_ligature_engraver over skips.
(ly:expect-warning "Ligature_engraver::stop_translation_timestep (): junking empty ligature")
(ly:expect-warning "cannot find start of ligature")
(ly:expect-warning "already have a ligature")
(ly:expect-warning "ligature was started here")
(ly:expect-warning "unterminated ligature")
(run "ligatures without heads" '() '((Staff) (Voice Kievan_ligature_engraver)) '(forbidBreak)
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (chord (make-music 'LigatureEvent 'span-direction STOP)) (skip 2)
                    (chord (make-music 'LigatureEvent 'span-direction START)) (skip 2) (skip 2)
                    (chord (make-music 'LigatureEvent 'span-direction STOP)) (skip 2)
                    (chord (make-music 'LigatureEvent 'span-direction START)) (skip 2)
                    (chord (make-music 'LigatureEvent 'span-direction START)) (skip 2)))))
(ly:check-expected-warnings)

;; Ligature_bracket_engraver, as far as it gets without note columns.
(ly:expect-warning "cannot find start of ligature")
(ly:expect-warning "already have a ligature")
(ly:expect-warning "ligature was started here")
(run "ligature brackets without columns" '(Note_heads_engraver Ligature_bracket_engraver) '((Staff) (Voice)) '()
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (chord (note 0 0 2) (span 'LigatureEvent STOP))
                    (chord (note 0 1 2) (span 'LigatureEvent START))
                    (chord (note 0 2 2) (span 'LigatureEvent START))
                    (chord (note 0 3 2) (span 'LigatureEvent STOP))
                    (chord (note 0 4 2) (span 'LigatureEvent START))))))
(ly:check-expected-warnings)

;; Episema_engraver, as far as it gets without note heads.
(ly:expect-warning "cannot find start of episema")
(ly:expect-warning "already have an episema")
(ly:expect-warning "episema was started here")
(ly:expect-warning "unterminated episema")
(run "episemata without heads" '() '((Staff) (Voice Episema_engraver)) '()
     (ctx 'Staff ""
          (ctx 'Voice ""
               (seq (chord (span 'EpisemaEvent STOP)) (skip 2)
                    (chord (span 'EpisemaEvent START)) (skip 2)
                    (chord (span 'EpisemaEvent START)) (skip 2)
                    (chord (span 'EpisemaEvent STOP)) (skip 2)
                    (chord (span 'EpisemaEvent START) (span 'EpisemaEvent STOP)) (skip 2)
                    (chord (span 'EpisemaEvent START)) (skip 2)))))
(ly:check-expected-warnings)

;; Fretboard_engraver.
(run "fret boards" '(Fretboard_engraver) '((FretBoards)) '()
     (ctx 'FretBoards ""
          (seq (chord (note -1 0 2) (note -1 2 2) (note -1 4 2))
               (chord (note -1 0 2) (note -1 2 2) (note -1 4 2))
               (chord (note -1 1 2 (make-music 'StringNumberEvent 'string-number 4)) (note -1 5 2)))
          '(assign chordChanges #t)))

(ly:set-option 'warning-as-error #f)
