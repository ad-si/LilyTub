%% Interprets music with a layout whose contexts hold only the beam and
%% tuplet engravers (and the Timing_translator), plus Scheme engravers
%% that stand in for the engravers that make note heads, stems, rests,
%% note columns and paper columns.  After the translation, the beams and the tuplet
%% brackets and numbers are printed: which stems each beam got, the
%% `beaming' the stems were given, and the bounds of the spanners.
%%
%% This exercises Beam_engraver, Auto_beam_engraver (and their grace
%% variants), Chord_tremolo_engraver and Tuplet_engraver in isolation.

#(define engrave-beams '())
#(define engrave-brackets '())
#(define engrave-numbers '())
#(define engrave-ids '())
#(define engrave-count 0)
%% Whether to print the state of the context after each time step.
#(define engrave-steps #f)

#(define (engrave-id! grob prefix moment)
  (set! engrave-ids (acons grob (format #f "~a~a@~a" prefix engrave-count moment) engrave-ids))
  (if (not (member prefix '("command" "musical")))
      (set! engrave-count (1+ engrave-count))))

#(define (engrave-name grob)
  (cond ((not (ly:grob? grob)) grob)
        ((assq grob engrave-ids) => cdr)
        (else (format #f "~a" grob))))

#(define (engrave-moment context)
  (let ((m (ly:context-current-moment context)))
    (if (zero? (ly:moment-grace m))
        (format #f "~a" (ly:moment-main m))
        (format #f "~a/g~a" (ly:moment-main m) (ly:moment-grace m)))))

%% What Note_heads_engraver, Stem_engraver, Rhythmic_column_engraver and
%% Rest_engraver do, as far as the engravers under test can tell.
#(define (engrave-standin context)
  (let ((notes '())
        (rests '())
        (scripts '()))
    (make-engraver
     (listeners
      ((note-event engraver event) (set! notes (cons event notes)))
      ((rest-event engraver event) (set! rests (cons event rests)))
      ((articulation-event engraver event) (set! scripts (acons 'Script event scripts)))
      ((fingering-event engraver event) (set! scripts (acons 'Fingering event scripts)))
      ((string-number-event engraver event) (set! scripts (acons 'StringNumber event scripts)))
      ;; A dynamic has the script-interface too, but is no script of a tuplet.
      ((absolute-dynamic-event engraver event) (set! scripts (acons 'DynamicText event scripts))))
     ((process-music engraver)
      (if (pair? notes)
          (let* ((now (engrave-moment context))
                 (heads (map (lambda (ev) (ly:engraver-make-grob engraver 'NoteHead ev)) (reverse notes)))
                 (stem (ly:engraver-make-grob engraver 'Stem (car heads)))
                 (column (ly:engraver-make-grob engraver 'NoteColumn '())))
            (for-each (lambda (head)
                        (ly:pointer-group-interface::add-grob stem 'note-heads head)
                        ;; The real extent needs the font.
                        (ly:grob-set-property! head 'X-extent '(0 . 1.3))
                        (ly:grob-set-property! head 'X-offset 0.25))
                      heads)
            (ly:grob-set-property! stem 'duration-log (ly:duration-log (ly:event-property (car notes) 'duration)))
            (ly:grob-set-object! column 'stem stem)
            (engrave-id! stem "s" now)
            (engrave-id! column "c" now)))
      (for-each (lambda (ev) (ly:engraver-make-grob engraver 'Rest ev)) (reverse rests))
      (for-each (lambda (script)
                  (engrave-id! (ly:engraver-make-grob engraver (car script) (cdr script))
                               (symbol->string (car script)) (engrave-moment context)))
                (reverse scripts)))
     ((stop-translation-timestep engraver)
      (if engrave-steps
          (format #t "~a: melisma ~s tuplet ~s\n" (engrave-moment context)
                  (ly:context-property context 'beamMelismaBusy)
                  (ly:tuplet-description? (ly:context-property context 'currentTupletDescription))))
      (set! notes '())
      (set! rests '())
      (set! scripts '()))
     (acknowledgers
      ((beam-interface engraver grob source)
       (if (not (memq grob engrave-beams))
           (set! engrave-beams (cons grob engrave-beams))))
      ((tuplet-bracket-interface engraver grob source)
       (set! engrave-brackets (cons grob engrave-brackets)))
      ((tuplet-number-interface engraver grob source)
       (set! engrave-numbers (cons grob engrave-numbers)))))))

%% What Paper_column_engraver does, as far as Tuplet_engraver can tell:
%% full-length tuplets end at the current columns.
#(define (engrave-columns context)
  (make-engraver
   ((start-translation-timestep engraver)
    (let ((now (engrave-moment context))
          (command (ly:engraver-make-grob engraver 'NonMusicalPaperColumn '()))
          (musical (ly:engraver-make-grob engraver 'PaperColumn '())))
      (engrave-id! command "command" now)
      (engrave-id! musical "musical" now)
      (ly:context-set-property! context 'currentCommandColumn command)
      (ly:context-set-property! context 'currentMusicalColumn musical)))))

#(define (engrave-array grob sym)
  (let ((array (ly:grob-object grob sym)))
    (if (ly:grob-array? array) (map engrave-name (ly:grob-array->list array)) array)))

#(define (engrave-bounds grob)
  (list (engrave-name (ly:spanner-bound grob LEFT #f)) (engrave-name (ly:spanner-bound grob RIGHT #f))))

#(define (engrave-report)
  (for-each
   (lambda (beam)
     (if (not (pair? (ly:grob-basic-properties beam)))
         (format #t "beam: dead\n")
         (let ((stems (ly:grob-object beam 'stems)))
           (format #t "beam: bounds ~s gap-count ~s\n" (engrave-bounds beam) (ly:grob-property beam 'gap-count))
           (for-each
            (lambda (stem)
              (format #t "  ~a ~s direction ~s\n" (engrave-name stem) (ly:grob-property stem 'beaming)
                      (let ((dir (ly:grob-property-data stem 'direction))) (if (procedure? dir) 'callback dir))))
            (if (ly:grob-array? stems) (ly:grob-array->list stems) '())))))
   (reverse engrave-beams))
  (for-each
   (lambda (bracket)
     (if (not (pair? (ly:grob-basic-properties bracket)))
         (format #t "bracket: dead\n")
         (format #t "bracket: bounds ~s columns ~s scripts ~s inner ~s number-bounds ~s parents ~s\n"
                 (engrave-bounds bracket)
                 (engrave-array bracket 'note-columns)
                 (engrave-array bracket 'scripts)
                 (let ((inner (ly:grob-object bracket 'tuplets)))
                   (if (ly:grob-array? inner) (map (lambda (b) (list-index (lambda (x) (eq? x b)) (reverse engrave-brackets))) (ly:grob-array->list inner)) inner))
                 (engrave-bounds (ly:grob-object bracket 'tuplet-number))
                 (let ((number (ly:grob-object bracket 'tuplet-number)))
                   (list (eq? (ly:grob-object number 'bracket) bracket)
                         (eq? (ly:grob-parent number X) bracket)
                         (eq? (ly:grob-parent number Y) bracket))))))
   (reverse engrave-brackets))
  (format #t "numbers: ~a\n" (map (lambda (number) (if (pair? (ly:grob-basic-properties number)) 'live 'dead)) (reverse engrave-numbers))))

%% The layout of the beams, as far as it can be computed without stems
%% that know where their note heads are: each stem gets a direction and a
%% horizontal position by a fixed rule, and each beam the positions of its
%% ends; then the beaming, the beam segments, the horizontal extent and the
%% stencil are printed.
#(define engrave-layout #f)

#(define (engrave-rounded x)
  (cond ((pair? x) (cons (engrave-rounded (car x)) (engrave-rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e5)) 1e5))
        (else x)))

#(define (engrave-layout-report)
  (let ((beam-index 0))
    (for-each
     (lambda (beam)
       (if (pair? (ly:grob-basic-properties beam))
           (let* ((stems (let ((array (ly:grob-object beam 'stems)))
                           (if (ly:grob-array? array) (ly:grob-array->list array) '())))
                  (mode (modulo beam-index 4))
                  (x 0.0)
                  (i 0))
             (for-each
              (lambda (stem)
                (ly:grob-set-property! stem 'direction
                                       (case mode
                                         ((0) UP)
                                         ((1) DOWN)
                                         ((2) (if (even? i) UP DOWN))
                                         (else (if (< (modulo (* (+ i beam-index) 7) 5) 3) UP DOWN))))
                (ly:grob-set-property! stem 'X-offset x)
                (set! x (+ x 1.0 (/ (modulo (* (+ i 1) (+ beam-index 3) 37) 200) 100.0)))
                (set! i (1+ i)))
              stems)
             (case (modulo beam-index 7)
               ((3) (ly:grob-set-property! beam 'grow-direction RIGHT))
               ((5) (ly:grob-set-property! beam 'grow-direction LEFT)))
             (ly:grob-set-property! beam 'quantized-positions
                                    (cons (/ (- (modulo (* beam-index 13) 17) 8) 4.0) (/ (- (modulo (* beam-index 29) 19) 9) 4.0)))
             (format #t "layout: mode ~a\n" mode)
             (ly:beam::calc-beaming beam)
             (for-each (lambda (stem) (format #t "  ~a ~s\n" (engrave-name stem) (ly:grob-property stem 'beaming))) stems)
             (format #t "  segments ~s\n" (engrave-rounded (ly:grob-property beam 'beam-segments)))
             (format #t "  X-positions ~s\n" (engrave-rounded (ly:grob-property beam 'X-positions)))
             (let ((stencil (ly:grob-property beam 'stencil)))
               (if (ly:stencil? stencil)
                   (format #t "  stencil ~s ~s ~s\n"
                           (engrave-rounded (ly:stencil-extent stencil X))
                           (engrave-rounded (ly:stencil-extent stencil Y))
                           (engrave-rounded (ly:stencil-expr stencil)))
                   (format #t "  stencil ~s\n" stencil)))))
       (set! beam-index (1+ beam-index)))
     (reverse engrave-beams))))

#(define (engrave-only def keep extra)
  (ly:context-def-modify
   def
   (ly:make-context-mod
    (append
     (filter-map (lambda (e) (and (not (member e keep)) (list 'remove e)))
                 (ly:context-def-lookup def 'consists))
     (map (lambda (e) (list 'consists e)) extra)))))

#(define engrave-voice-engravers
  '(Auto_beam_engraver Beam_engraver Grace_auto_beam_engraver Grace_beam_engraver Chord_tremolo_engraver Tuplet_engraver))

engrave =
#(define-void-function (music) (ly:music?)
  (let ((layout (ly:output-def-clone $defaultlayout)))
    (ly:output-def-set-variable! layout 'Score (engrave-only (ly:output-def-lookup layout 'Score) '(Timing_translator) (list engrave-columns)))
    (ly:output-def-set-variable! layout 'Staff (engrave-only (ly:output-def-lookup layout 'Staff) '() '()))
    (ly:output-def-set-variable! layout 'line-thickness 0.1)
    (ly:output-def-set-variable! layout 'blot-diameter 0.07)
    (ly:output-def-set-variable! layout 'Voice
                                 (engrave-only (ly:output-def-lookup layout 'Voice) engrave-voice-engravers (list engrave-standin)))
    (set! engrave-beams '())
    (set! engrave-brackets '())
    (set! engrave-numbers '())
    (set! engrave-ids '())
    (set! engrave-count 0)
    (ly:run-translator (fold (lambda (f m) (f m)) music toplevel-music-functions) layout)
    (engrave-report)
    (if engrave-layout (engrave-layout-report))
    (newline)))
