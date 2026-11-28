(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (basename-of s)
  (let ((i (string-rindex s #\/))) (if i (substring s (+ i 1)) s)))

;; Floats are rounded to 6 decimals and negative zero becomes zero (the
;; oracle is built with fused multiply-add); file names depend on where
;; the fonts are installed.
(define (clean x)
  (cond ((pair? x) (cons (clean (car x)) (clean (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (+ 0.0 (/ (round (* x 1e6)) 1e6)))
        ((and (string? x) (string-index x #\/)) (basename-of x))
        (else x)))

(define (try thunk) (catch #t thunk (lambda (key . args) (list key args))))

(define (show s)
  (if (ly:stencil? s)
      (clean (list (ly:stencil-expr s) (ly:stencil-extent s 0) (ly:stencil-extent s 1)))
      s))

;; The variables of a layout at a staff size of 20 points whose paper has
;; been merged in, as far as the tested code looks at them.
(define (set-up-layout-scope! scope)
  (let* ((pt (/ 25.4 72.27))
         (fonts '((music . "emmentaler") (serif . "LilyPond Serif") (sans . "LilyPond Sans Serif") (typewriter . "LilyPond Monospace"))))
    (module-define! scope 'mm 1.0)
    (module-define! scope 'in 25.4)
    (module-define! scope 'pt pt)
    (layout-set-absolute-staff-size-in-module scope (* 20 pt))
    ;; A layout is scaled to staff spaces.
    (module-define! scope 'line-thickness 0.1)
    (module-define! scope 'blot-diameter 0.08)
    (module-define! scope 'property-defaults
                    `((fonts . ,fonts) (baseline-skip . 3) (word-space . 0.6) (replacement-alist . ())
                      (string-transformers . (,ly:perform-text-replacements))))))

;; Runs (body make-grob make-grob-from-alist layout).
(define (with-grob-factory body)
  (if (defined? 'lilypot:make-grob)
      (let ((layout (ly:make-output-def)))
        (set-up-layout-scope! (ly:output-def-scope layout))
        ;; The global context appends the property defaults of the layout
        ;; to every grob description.
        (body (lambda (name)
                (lilypot:make-grob (append (assq-ref all-grob-descriptions name) (ly:output-def-lookup layout 'property-defaults))
                                   layout))
              (lambda (alist) (lilypot:make-grob alist layout))
              layout))
      (let* ((done #f)
             (layout (ly:output-def-clone $defaultlayout))
             (eng (lambda (context)
                    (make-engraver
                     ((process-music engraver)
                      (if (not done)
                          (begin
                            (set! done #t)
                            (body (lambda (name) (ly:engraver-make-grob engraver name '()))
                                  (lambda (alist)
                                    (set-object-property! 'LilypotTestGrob 'translation-type? ly:grob-properties?)
                                    (set-object-property! 'LilypotTestGrob 'is-grob? #t)
                                    (ly:context-set-property! context 'LilypotTestGrob (ly:make-grob-properties alist))
                                    (ly:engraver-make-grob engraver 'LilypotTestGrob '()))
                                  layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (set-up-layout-scope! (ly:output-def-scope layout))
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

;;; Line spanners, volta brackets, ottava brackets, piano pedal brackets
;;; and sustain pedals: the callbacks of lily/line-spanner.cc,
;;; volta-bracket.cc, ottava-bracket.cc, piano-pedal-bracket.cc and
;;; sustain-pedal.cc on grobs whose bounds, parents and properties are set
;;; up by hand.  The grobs have no staff symbol and are not broken.

(define (line-spanner-tests make-grob make-grob-from-alist layout)
  (define made '())
  (define (keep g) (set! made (cons g made)) g)
  (define (make class name interfaces props)
    (keep (make-grob-from-alist
           (append props `((meta . ((name . ,name) (classes . (,class)) (interfaces . ,(cons 'grob-interface interfaces)))))))))
  (define (item name . props) (make 'Item name '() props))
  (define (item-with interfaces name . props) (make 'Item name interfaces props))
  (define (column name . props) (make 'Paper_column name '() props))
  (define (named name) (keep (make-grob name)))
  (define (set-parents! g x y)
    (if x (ly:grob-set-parent! g 0 x))
    (if y (ly:grob-set-parent! g 1 y)))
  (define (show-info alist)
    (clean (map (lambda (entry) (if (ly:stencil? (cdr entry)) (cons (car entry) (show (cdr entry))) entry)) alist)))

  ;; A system-like root, two columns, a vertical alignment with one staff
  ;; group, and one note-like item per column.
  (define root (item 'Root))
  (define col-l (column 'ColL))
  (define col-r (column 'ColR))
  (define valign (item-with '(align-interface) 'VAlign))
  (define staff (item-with '(axis-group-interface) 'StaffGroup))
  (define note-l (item 'NoteL '(X-extent . (0 . 1.3)) '(Y-extent . (-0.5 . 0.5))))
  (define note-r (item 'NoteR '(X-extent . (0 . 1.3)) '(Y-extent . (-0.5 . 0.5))))
  ;; Notes outside of any staff group.
  (define loose-l (item 'LooseL '(X-extent . (0 . 1)) '(Y-extent . (-0.5 . 0.5))))
  (define loose-r (item 'LooseR '(X-extent . (-0.2 . 1)) '(Y-extent . (-1 . 0.5))))

  (define (spanner name left right . props)
    (let ((g (named name)))
      (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
      (ly:spanner-set-bound! g LEFT left)
      (ly:spanner-set-bound! g RIGHT right)
      g))

  (ly:set-option 'warning-as-error #t)

  (set-parents! col-l root root)
  (set-parents! col-r root root)
  (set-parents! valign root root)
  (set-parents! staff root valign)
  (set-parents! note-l col-l staff)
  (set-parents! note-r col-r staff)
  (set-parents! loose-l col-l root)
  (set-parents! loose-r col-r root)
  (ly:grob-translate-axis! col-l 10 X)
  (ly:grob-translate-axis! col-r 30 X)
  (ly:grob-translate-axis! staff -7 Y)
  (ly:grob-translate-axis! note-l 0.25 X)
  (ly:grob-translate-axis! note-l -1 Y)
  (ly:grob-translate-axis! note-r 1.5 Y)
  (ly:grob-translate-axis! loose-l 2 Y)
  (ly:grob-translate-axis! loose-r 0.5 X)
  (ly:grob-translate-axis! loose-r -3 Y)

  ;; ---- Line_spanner: Glissando ----
  (let ((g (spanner 'Glissando note-l note-r)))
    (t 'glissando (show-info (ly:grob-property g 'left-bound-info)) (show-info (ly:grob-property g 'right-bound-info)))
    (t (ly:grob-property g 'normalized-endpoints) (ly:grob-property g 'cross-staff))
    (t (show (ly:grob-property g 'stencil)))
    (t (show (ly:line-spanner::print g))))
  ;; the styles of the line
  (for-each
   (lambda (style)
     (let ((g (spanner 'Glissando note-l note-r `(style . ,style))))
       (t style (show (ly:line-spanner::print g)))))
   '(dashed-line dotted-line zigzag none line unknown))
  (let ((g (spanner 'Glissando note-l note-r '(style . dashed-line) '(dash-fraction . 0.7) '(dash-period . 2.5) '(thickness . 2))))
    (t 'dashes (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r '(style . dashed-line) '(dash-period . -1))))
    (t 'dashes (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r '(style . zigzag) '(zigzag-width . 2) '(zigzag-length . 0.4))))
    (t 'zigzag (show (ly:line-spanner::print g))))
  ;; extra-dy, font-size (which scales paddings), normalized endpoints
  (let ((g (spanner 'Glissando note-l note-r '(extra-dy . 3) '(font-size . 6))))
    (t 'extra-dy (show-info (ly:grob-property g 'left-bound-info)) (show-info (ly:grob-property g 'right-bound-info)))
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r '(normalized-endpoints . (0.25 . 0.5)))))
    (t 'endpoints (show (ly:line-spanner::print g))))
  ;; bound details: explicit coordinates, arrows, texts, stencil placement
  (let ((g (spanner 'Glissando note-l note-r
                    '(bound-details . ((left . ((X . 1) (Y . 2) (padding . 0.5) (arrow . #t)))
                                       (right . ((X . 9) (Y . -1) (padding . 1) (arrow . #t))))))))
    (t 'explicit (show-info (ly:grob-property g 'left-bound-info)) (show-info (ly:grob-property g 'right-bound-info)))
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r
                    '(arrow-length . 2) '(arrow-width . 0.25)
                    '(bound-details . ((left . ((padding . 0.5) (attach-dir . 1) (arrow . 1)))
                                       (right . ((padding . 1) (attach-dir . 0) (arrow . #t))))))))
    (t 'arrows (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r
                    '(bound-details . ((left . ((text . "gliss.") (padding . 0.5) (attach-dir . 1) (stencil-align-dir-y . -1)
                                                (stencil-offset . (0.5 . 0.25))))
                                       (right . ((text . "x") (padding . 0.25) (stencil-align-dir-y . 0.5))))))))
    (t 'texts (show-info (ly:grob-property g 'left-bound-info)))
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r '(font-size . -3)
                    '(bound-details . ((left . ((text . "gliss.") (padding . 0.5) (stencil-offset . (0.5 . 0.25))))
                                       (right . ((text . 5) (stencil-offset . 3) (stencil-align-dir-y . up) (padding . wide))))))))
    (t 'texts (show (ly:line-spanner::print g))))
  ;; the default details, and details that are no list
  (let ((g (spanner 'Glissando note-l note-r '(bound-details . ((default . ((padding . 2) (Y . 0.5))))))))
    (t 'default (show-info (ly:grob-property g 'left-bound-info)) (show-info (ly:grob-property g 'right-bound-info)))
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r '(bound-details . ()))))
    (t 'empty (show-info (ly:grob-property g 'left-bound-info)) (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r '(bound-details . ((left . 5))))))
    (t 'no-list (try (lambda () (ly:line-spanner::calc-left-bound-info g)))
       (show-info (ly:line-spanner::calc-right-bound-info g))))
  ;; gaps that leave no room for a line
  (let ((g (spanner 'Glissando note-l note-r '(bound-details . ((left . ((padding . 12))) (right . ((padding . 12))))))))
    (t 'no-room (ly:line-spanner::print g)))
  (let ((g (spanner 'Glissando note-l note-r
                    '(bound-details . ((left . ((X . 5) (Y . 0) (text . "wide text"))) (right . ((X . 7) (Y . 0))))))))
    (t 'short (show (ly:line-spanner::print g))))
  ;; neighbours and dots
  (let ((g (spanner 'Glissando note-l note-r
                    '(bound-details . ((left . ((adjust-on-neighbor . #t) (start-at-dot . #t) (attach-dir . 1)))
                                       (right . ((adjust-on-neighbor . #t) (end-on-accidental . #t) (end-on-note . #t)))))))
        (left-neighbor (item 'LeftNeighbor '(X-extent . (0 . 4))))
        (right-neighbor (item 'RightNeighbor '(X-extent . (-2 . 1))))
        (dot (item 'Dot '(X-extent . (0 . 0.5)))))
    (set-parents! left-neighbor col-l #f)
    (set-parents! right-neighbor col-r #f)
    (set-parents! dot note-l #f)
    (ly:grob-translate-axis! dot 2 X)
    (t 'neighbors (show-info (ly:line-spanner::calc-left-bound-info g)) (show-info (ly:line-spanner::calc-right-bound-info g)))
    (ly:grob-set-object! g 'left-neighbor left-neighbor)
    (ly:grob-set-object! g 'right-neighbor right-neighbor)
    (t (show-info (ly:line-spanner::calc-left-bound-info g)) (show-info (ly:line-spanner::calc-right-bound-info g)))
    (ly:grob-set-object! note-l 'dot dot)
    (t (show-info (ly:line-spanner::calc-left-bound-info g)) (show-info (ly:line-spanner::calc-right-bound-info g)))
    (ly:grob-translate-axis! dot 5 X)
    (t (show-info (ly:line-spanner::calc-left-bound-info g)))
    (t (show (ly:line-spanner::print g)))
    (ly:grob-set-object! note-l 'dot '()))
  ;; bounds without a vertical axis group
  (let ((g (spanner 'Glissando loose-l loose-r)))
    (ly:expect-warning "bound item has no parent vertical axis group")
    (t 'loose (show-info (ly:grob-property g 'left-bound-info)))
    (ly:expect-warning "bound item has no parent vertical axis group")
    (t (show-info (ly:grob-property g 'right-bound-info)))
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l loose-r)))
    (ly:expect-warning "bound item has no parent vertical axis group")
    (t 'mixed (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l loose-r '(bound-details . ((left . ((Y . 1))) (right . ((Y . 2) (X . 3)))))))) 
    (ly:expect-warning "bound item has no parent vertical axis group")
    (t 'mixed (show (ly:line-spanner::print g))))
  ;; bound infos that are not computed
  (let ((g (spanner 'Glissando note-l note-r '(left-bound-info . ((X . 1) (Y . 1))) '(right-bound-info . ((X . 4) (Y . 5))))))
    (ly:expect-warning "no common-Y in bound details")
    (ly:expect-warning "no common-Y in bound details")
    (t 'given (show (ly:line-spanner::print g))))
  (let ((g (spanner 'Glissando note-l note-r)) (order '()))
    (ly:grob-set-property! g 'left-bound-info (lambda (grob) (set! order (cons 'left order)) `((X . 1) (Y . 1) (common-Y . ,staff))))
    (ly:grob-set-property! g 'right-bound-info (lambda (grob) (set! order (cons 'right order)) `((X . 4) (Y . 5) (common-Y . ,root))))
    (t 'order (show (ly:line-spanner::print g)) (reverse order)))
  ;; cross-staff
  (let ((g (spanner 'Glissando note-l note-r)) (staff-symbol (item 'StaffSymbolA)))
    (t 'cross-staff (ly:line-spanner::calc-cross-staff g))
    (ly:grob-set-object! note-l 'staff-symbol staff-symbol)
    (t (ly:line-spanner::calc-cross-staff g))
    (ly:grob-set-object! note-r 'staff-symbol staff-symbol)
    (t (ly:line-spanner::calc-cross-staff g) (ly:line-spanner::calc-cross-staff note-l) (ly:line-spanner::calc-cross-staff 5))
    (ly:grob-set-object! note-l 'staff-symbol '())
    (ly:grob-set-object! note-r 'staff-symbol '()))
  (t 'errors (try (lambda () (ly:line-spanner::calc-left-bound-info note-l))) (try (lambda () (ly:line-spanner::calc-right-bound-info 1)))
     (try (lambda () (ly:horizontal-line-spanner::calc-left-bound-info-and-text 'x))))

  ;; ---- Horizontal_line_spanner: TextSpanner ----
  (let ((g (spanner 'TextSpanner note-l note-r)))
    (t 'text-spanner (show-info (ly:grob-property g 'left-bound-info)) (show-info (ly:grob-property g 'right-bound-info)))
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'TextSpanner loose-l loose-r '(text . "cresc.") '(style . line)
                    '(bound-details . ((left . ((padding . 0.25) (attach-dir . -1) (Y . 9))) (right . ((padding . 0.25) (arrow . #t))))))))
    (t 'text-spanner (show-info (ly:horizontal-line-spanner::calc-left-bound-info g))
       (show-info (ly:horizontal-line-spanner::calc-right-bound-info g)))
    (t (show-info (ly:horizontal-line-spanner::calc-left-bound-info-and-text g)))
    (ly:grob-set-property! g 'left-bound-info ly:horizontal-line-spanner::calc-left-bound-info-and-text)
    (t (show (ly:line-spanner::print g))))
  (let ((g (spanner 'TextSpanner note-l note-r '(text . "rit.")
                    '(bound-details . ((left . ((text . "own") (padding . 0.25) (attach-dir . -1))) (right . ((padding . 0.25))))))))
    (t 'text-spanner (show-info (ly:horizontal-line-spanner::calc-left-bound-info-and-text g))))
  (let ((g (spanner 'Glissando note-l note-r '(text . "gl."))))
    (t 'and-text (show-info (ly:line-spanner::calc-left-bound-info-and-text g))))

  ;; ---- Volta_bracket_interface ----
  (let ((g (spanner 'VoltaBracket loose-l loose-r '(text . "1.") '(shorten-pair . (0 . 0)))))
    (t 'volta (show (ly:grob-property g 'stencil)) (ly:grob-property g 'edge-height)))
  (let ((g (spanner 'VoltaBracket loose-l loose-r '(text . "2.") '(shorten-pair . (0.5 . 1.5)) '(direction . -1) '(edge-height . (1 . 0))
                    '(bracket-flare . (0.5 . 0.25)) '(volta-number-offset . (2 . 0.5)) '(thickness . 3))))
    (t 'volta (show (ly:volta-bracket-interface::print g))))
  (let ((g (spanner 'VoltaBracket loose-l loose-r '(text . "3.") '(shorten-pair . (0 . 0)) '(direction . 0) '(style . dashed-line))))
    (t 'volta (show (ly:volta-bracket-interface::print g)) (ly:grob-property g 'style))
    (t (show (ly:volta-bracket-interface::print g))))
  (let ((g (spanner 'VoltaBracket loose-l loose-r '(text . "4.") '(shorten-pair . (0 . 0)) '(style . dashed-line) '(dashed-edge . #t)
                    '(X-positions . (2 . 11.5)))))
    (t 'volta (show (ly:volta-bracket-interface::print g)) (ly:grob-property g 'style)))

  ;; ---- Ottava_bracket ----
  (let ((g (spanner 'OttavaBracket loose-l loose-r '(text . "8va") '(direction . 1))))
    (t 'ottava (show (ly:grob-property g 'stencil)) (ly:grob-property g 'style))
    ;; the style has changed
    (t (show (ly:ottava-bracket::print g))))
  (let ((g (spanner 'OttavaBracket note-l note-r '(text . "15") '(direction . -1) '(dashed-edge . #t) '(shorten-pair . (1 . 2))
                    '(edge-height . (0.5 . 1.5)) '(bracket-flare . (0.25 . 0.5)) '(minimum-length . 30))))
    (t 'ottava (show (ly:ottava-bracket::print g)) (ly:grob-property g 'style)))
  (let ((g (spanner 'OttavaBracket loose-l loose-r '(direction . 1) '(style . line))))
    (t 'ottava (show (ly:ottava-bracket::print g))))
  ;; a bracket too short to be drawn
  (let ((g (spanner 'OttavaBracket loose-l loose-l '(text . "8va bassa") '(direction . 1) '(shorten-pair . (0 . 0)) '(minimum-length . -20))))
    (t 'ottava (show (ly:ottava-bracket::print g))))
  ;; note columns without note heads
  (let* ((nc-l (item-with '(note-column-interface) 'ColumnL '(X-extent . (0 . 1.2))))
         (nc-r (item-with '(note-column-interface) 'ColumnR '(X-extent . (-0.1 . 1.4))))
         (g (begin (set-parents! nc-l col-l #f) (set-parents! nc-r col-r #f)
                   (spanner 'OttavaBracket nc-l nc-r '(text . "8") '(direction . 1)))))
    (t 'ottava (show (ly:ottava-bracket::print g))))

  ;; ---- Piano_pedal_bracket ----
  (let ((g (spanner 'PianoPedalBracket loose-l loose-r)))
    (t 'pedal-bracket (show (ly:grob-property g 'stencil))))
  (let ((g (spanner 'PianoPedalBracket note-l loose-r '(edge-height . (0.5 . 2)) '(bracket-flare . (0 . 1)) '(shorten-pair . (1 . -1))
                    '(thickness . 2) '(style . dashed-line))))
    (t 'pedal-bracket (show (ly:piano-pedal-bracket::print g)) (ly:grob-property g 'style)))
  (let ((g (spanner 'PianoPedalBracket loose-l loose-r)) (text (item 'PedalText '(X-extent . (-0.5 . 3)))))
    (set-parents! text col-l #f)
    (ly:grob-translate-axis! text 1 X)
    (ly:grob-set-object! g 'pedal-text text)
    (t 'pedal-bracket (show (ly:piano-pedal-bracket::print g)))
    (ly:grob-set-property! g 'bound-padding 0.25)
    (t (show (ly:piano-pedal-bracket::print g))))
  (let ((g (spanner 'PianoPedalBracket loose-l loose-l)))
    (t 'pedal-bracket (show (ly:piano-pedal-bracket::print g))))

  ;; ---- Sustain_pedal ----
  (for-each
   (lambda (text)
     (let ((g (named 'SustainPedal)))
       (ly:grob-set-property! g 'text text)
       (t 'sustain-pedal text (show (ly:sustain-pedal::print g)))))
   (list "Ped." "*" "*Ped." "P-e-d" "Pe" "Ped" "PedPed" "xyz" "" " " "Péd"))
  (let ((g (named 'SustainPedal)))
    (ly:grob-set-property! g 'text "Ped.")
    (ly:grob-set-property! g 'font-size -3)
    (t 'sustain-pedal (show (ly:grob-property g 'stencil)) (ly:font-name (ly:grob-property g 'font))))
  (t (try (lambda () (ly:sustain-pedal::print 5))))

  (for-each ly:grob-suicide! made)
  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory line-spanner-tests)
