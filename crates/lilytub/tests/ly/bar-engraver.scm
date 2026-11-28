;;; Bar_engraver: which bar lines it makes, with which glyphs, and the
;;; context properties it writes.  The score consists of the Bar_engraver
;;; (in Staff), the Timing_translator and Scheme engravers that record.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(define (report tag grob source)
  (case (grob::name grob)
    ((BarLine)
     (if (eq? tag 'new)
         (t 'bar-line (map (lambda (p) (show (ly:grob-property-data grob p))) '(glyph glyph-left glyph-right))
            (show (ly:grob-property grob 'cause)) (translator-string source))))
    ((SpanBarStub)
     (if (eq? tag 'step)
         (t 'stub (ly:grob-property-data grob 'allow-span-bar) (ly:grob-property-data grob 'allow-span-bar-above))))))

;; Prints what the Bar_engraver left in the contexts at the end of each
;; time step.
(define (staff-probe context)
  (make-engraver
   ((process-music engraver)
    (t 'process-music (show (ly:context-current-moment context))
       (show (ly:context-property context 'currentBarLine)) (ly:context-property context 'forbidBreak)))
   ((stop-translation-timestep engraver)
    (t 'stop (show (ly:context-property context 'currentBarLine))))))

;; Like Paper_column_engraver, allows breaks again after each time step.
(define (break-resetter context)
  (make-engraver
   ((stop-translation-timestep engraver) (ly:context-unset-property context 'forbidBreak))))

;; A spanner that wants to end at bar lines: started in the first time
;; step, ended (announced) in every later one.
(define (hairpin-engraver context)
  (let ((hairpin #f))
    (make-engraver
     ((process-music engraver)
      (if hairpin
          (ly:engraver-announce-end-grob engraver hairpin '())
          (begin
            (set! hairpin (ly:engraver-make-grob engraver 'Hairpin '()))
            (ly:spanner-set-bound! hairpin LEFT (ly:context-property context 'currentMusicalColumn)))))
     ((stop-translation-timestep engraver)
      (t 'hairpin-bounds (show (ly:spanner-bound hairpin LEFT)) (show (ly:spanner-bound hairpin RIGHT)))))))

;; A SpanBarStub in every time step.
(define (stub-engraver context)
  (make-engraver
   ((process-music engraver) (ly:engraver-make-grob engraver 'SpanBarStub '()))))

(define (layout . staff-extras)
  (bare-layout `((Score Timing_translator ,column-engraver ,break-resetter ,(recording-engraver report))
                 (Staff Bar_engraver ,staff-probe ,@staff-extras))))

(define (note . dur) (make-music 'NoteEvent 'duration (apply ly:make-duration dur) 'pitch (ly:make-pitch 0 0)))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (sim . ms) (make-music 'SimultaneousMusic 'elements ms))
(define (set-timing sym val) (context-spec-music (make-property-set sym val) 'Timing))
(define (set-staff sym val) (context-spec-music (make-property-set sym val) 'Staff))
(define (event name . props) (apply make-music name props))

(define (scenario title music . staff-extras)
  (t '---- title)
  (run-engravers (apply layout staff-extras) music))

(ly:set-option 'warning-as-error #t)

(scenario "measure bars" (seq (note 0) (note 1) (note 1) (note 0)))

(scenario "whichBar, also at the start"
          (seq (set-timing 'whichBar ".|:") (note 1) (set-timing 'whichBar "||") (note 1) (set-timing 'whichBar "") (note 0)))

;; \fine ends the music, so it comes last.
(scenario "section, jumps, fine"
          (seq (note 0) (event 'SectionEvent) (note 1) (event 'SectionEvent) (note 1)
               (event 'CodaMarkEvent) (note 2) (event 'DalSegnoEvent) (note 2) (event 'AdHocJumpEvent) (note 1)
               (sim (event 'CodaMarkEvent) (event 'SectionEvent)) (note 0)
               (event 'FineEvent)))

(scenario "fine and section" (seq (note 1) (sim (event 'FineEvent) (event 'SectionEvent))))

(scenario "fine within a measure" (seq (note 1) (event 'FineEvent)))

(scenario "events at the start"
          (seq (sim (event 'SectionEvent) (event 'CodaMarkEvent) (event 'SegnoMarkEvent)) (note 0) (note 0)))

(scenario "fine at the start" (event 'FineEvent))

(scenario "repeat commands"
          (seq (set-timing 'repeatCommands '(start-repeat)) (note 0)
               (set-timing 'repeatCommands '((end-repeat 1))) (note 0)
               (set-timing 'repeatCommands '((start-repeat 2) (end-repeat 1))) (note 0)
               (set-timing 'repeatCommands '((start-repeat 1))) (note 0)
               (set-timing 'repeatCommands '((end-repeat 0) (volta "1."))) (note 0)
               (set-timing 'printTrivialVoltaRepeats #t)
               (set-timing 'repeatCommands '((start-repeat 1) (end-repeat 0))) (note 0)
               (set-timing 'repeatCommands '((start-repeat x) (end-repeat 2.0) end-repeat)) (note 1)
               (set-timing 'repeatCommands '(start-repeat)) (note 1)
               (set-timing 'repeatCommands '()) (note 0)))

(scenario "initial repeat bar"
          (seq (set-timing 'printInitialRepeatBar #t) (set-timing 'repeatCommands '(start-repeat)) (note 0)
               (set-timing 'repeatCommands '()) (note 0)))

(scenario "segno as bar line"
          (seq (set-timing 'segnoStyle 'bar-line)
               (event 'SegnoMarkEvent) (note 0)
               (event 'SegnoMarkEvent 'label 2) (note 0)
               (event 'SegnoMarkEvent) (note 0)
               (set-timing 'repeatCommands '(start-repeat)) (event 'SegnoMarkEvent) (note 0)
               (set-timing 'repeatCommands '((end-repeat 1))) (event 'SegnoMarkEvent) (note 0)
               (set-timing 'repeatCommands '(start-repeat (end-repeat 1))) (event 'SegnoMarkEvent) (note 0)
               (set-timing 'repeatCommands '())
               (set-timing 'segnoStyle 'mark) (event 'SegnoMarkEvent) (note 0)))

(scenario "segno and fine"
          (seq (set-timing 'segnoStyle 'bar-line) (note 0) (sim (event 'SegnoMarkEvent) (event 'FineEvent))))

(scenario "segno, fine and start of a repeat"
          (seq (set-timing 'segnoStyle 'bar-line) (note 0)
               (set-timing 'repeatCommands '(start-repeat)) (sim (event 'SegnoMarkEvent) (event 'FineEvent))))

(scenario "segno at the start"
          (seq (set-timing 'segnoStyle 'bar-line) (event 'SegnoMarkEvent 'label 1) (note 0) (note 0)))

(scenario "caesura"
          (seq (note 1)
               (event 'CaesuraEvent) (note 1)
               (set-staff 'caesuraType '((bar-line . "||") (underlying-bar-line . "x"))) (event 'CaesuraEvent) (note 1)
               (event 'CaesuraEvent) (note 2)
               (set-staff 'caesuraType '((underlying-bar-line . ";") (bar-line . not-a-string)))
               (event 'CaesuraEvent) (note 2)
               (set-staff 'caesuraTypeTransform
                          (lambda (context caesura-type observations)
                            (t 'transform (show context) caesura-type observations)
                            '((bar-line . "'"))))
               (event 'CaesuraEvent 'articulations
                      (list (event 'ArticulationEvent 'articulation-type 'fermata)
                            (event 'ArticulationEvent 'articulation-type "string")
                            (event 'ArticulationEvent 'articulation-type 'accent)))
               (note 1)
               (set-staff 'caesuraTypeTransform (lambda (context caesura-type observations) 'not-an-alist))
               (event 'CaesuraEvent) (note 1)
               (set-staff 'caesuraTypeTransform #f)
               (set-staff 'caesuraType '(junk (bar-line . ";")))
               (event 'CaesuraEvent) (note 0)))

;; The second, different caesura event is refused.
(ly:expect-warning "conflict with event: `caesura-event'")
(ly:expect-warning "discarding event: `caesura-event'")
(scenario "two caesuras at once"
          (seq (note 1)
               (set-staff 'caesuraType '((bar-line . "||")))
               (sim (event 'CaesuraEvent) (event 'CaesuraEvent 'articulations (list (event 'ArticulationEvent 'articulation-type 'fermata))))
               (note 1)))

(ly:check-expected-warnings)

(scenario "submeasure bars"
          (seq (set-timing 'submeasureBarsEnabled #t)
               (note 2) (note 2) (note 2) (note 2)
               (set-timing 'submeasureStructure '(1 2 1))
               (note 2) (note 2) (note 2) (note 2)
               (set-timing 'beatBase 1/8)
               (set-timing 'submeasureStructure '(3 3/2 1/2))
               (note 3) (note 3) (note 3) (note 3) (note 3) (note 3) (note 3) (note 3)
               (set-timing 'submeasureBarType '())
               (note 2) (note 2) (note 2) (note 2)
               (set-timing 'submeasureBarType ",")
               (set-timing 'submeasureStructure '())
               (set-timing 'measureBarType '())
               (note 1) (note 1) (note 1)))

(scenario "submeasure bars and grace notes"
          (seq (set-timing 'submeasureBarsEnabled #t)
               (set-timing 'submeasureStructure '(1 1 1 1))
               (note 2)
               (make-music 'GraceMusic 'element (seq (note 3) (note 3)))
               (note 2) (note 1)))

(scenario "breaks between bar lines allowed"
          (seq (set-timing 'forbidBreakBetweenBarLines #f) (note 1) (note 1) (note 1)))

(scenario "no automatic bar lines"
          (seq (set-timing 'measureBarType '()) (note 0) (note 0) (event 'SectionEvent) (set-timing 'sectionBarType '()) (note 0)))

(scenario "spanners ending at bar lines"
          (seq (note 1) (note 1) (note 1))
          hairpin-engraver)

(scenario "span bar stubs"
          (seq (note 1) (note 1) (note 1))
          stub-engraver)

(scenario "a staff created later"
          (seq (note 0)
               (make-music 'ContextSpeccedMusic 'create-new #t 'context-type 'Staff 'property-operations '()
                           'element (seq (note 1) (note 1) (note 0)))
               (note 1)
               (make-music 'ContextSpeccedMusic 'create-new #t 'context-type 'Staff 'property-operations '()
                           'element (seq (note 1) (note 0)))))

(ly:check-expected-warnings)
(ly:set-option 'warning-as-error #f)
