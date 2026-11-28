;;; Grobs: properties, callbacks, objects, interfaces, life and death.
;;;
;;; LilyPond has no procedure that makes a grob outside of an engraver.
;;; There, this program runs inside a Scheme engraver of a throw-away score
;;; and makes its grobs with ly:engraver-make-grob.  LilyTub has no
;;; engravers yet and uses the test-only primitive lilytub:make-grob, which
;;; makes the same object (class chosen from meta.classes, layout set).
;;;
;;; Diagnostics are part of the comparison: warnings are errors while the
;;; tests run, so every warning and programming error must be announced
;;; with ly:expect-warning, and every announced one must occur.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))

(define (try thunk) (catch #t thunk (lambda (key . args) (list key args))))

;; Runs (body make-grob make-grob-from-alist layout).
(define (with-grob-factory body)
  (if (defined? 'lilytub:make-grob)
      (let ((layout (ly:make-output-def)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (body (lambda (name) (lilytub:make-grob name layout))
              (lambda (alist) (lilytub:make-grob alist layout))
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
                                  ;; A grob from an arbitrary alist: define a
                                  ;; grob the parent contexts know nothing of.
                                  (lambda (alist)
                                    (set-object-property! 'LilytubTestGrob 'translation-type? ly:grob-properties?)
                                    (set-object-property! 'LilytubTestGrob 'is-grob? #t)
                                    (ly:context-set-property! context 'LilytubTestGrob (ly:make-grob-properties alist))
                                    (ly:engraver-make-grob engraver 'LilytubTestGrob '()))
                                  layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

(define (meta name class . interfaces)
  `(meta . ((name . ,name) (classes . (,class)) (interfaces . ,interfaces))))

(define (grob-tests make-grob make-grob-from-alist layout)
  (ly:set-option 'warning-as-error #t)

  ;; ---- classes, names, interfaces ----
  (let ((nh (make-grob 'NoteHead))
        (sl (make-grob 'Slur))
        (pc (make-grob 'PaperColumn))
        (nmpc (make-grob 'NonMusicalPaperColumn)))
    (t (map ly:grob? (list nh sl pc nmpc 1 'NoteHead)))
    (t (map ly:item? (list nh sl pc nmpc 1)))
    (t (map ly:spanner? (list nh sl pc nmpc 1)))
    (t nh sl pc nmpc (list nh))
    (t (ly:grob-interfaces nh))
    (t (ly:grob-interfaces sl))
    (t (ly:grob-interfaces pc))
    (t (equal? (ly:grob-basic-properties nh) (assq-ref all-grob-descriptions 'NoteHead)))
    (t (eq? (ly:grob-layout nh) layout) (ly:output-def? (ly:grob-layout sl)))
    (t (map car (car (ly:grob-alist-chain nh))) (length (ly:grob-alist-chain nh)) (caddr (ly:grob-alist-chain nh 'global)))
    (t (eq? (cadr (ly:grob-alist-chain sl)) (ly:grob-basic-properties sl)))
    (t (ly:grob-property-data nh 'X-extent) (ly:grob-property-data nh 'Y-extent))
    (t (ly:grob-property-data nh 'vertical-skylines) (ly:grob-property-data nh 'horizontal-skylines))
    (t (ly:grob-property-data sl 'X-extent) (ly:grob-property-data sl 'Y-extent))
    (t (ly:grob-parent nh 0) (ly:grob-parent nh 1 'none) (ly:grob-system nh) (ly:grob-property nh 'cause))
    (t (eq? (ly:grob-original nh) nh) (ly:item-break-dir nh) (ly:item-get-column nh))
    (t (equal? nh nh) (equal? nh (make-grob 'NoteHead)) (eq? nh nh))
    (for-each ly:grob-suicide! (list nh sl pc nmpc)))

  ;; ---- grobs from alists ----
  (let* ((a (make-grob-from-alist `((thickness . 2) ,(meta 'Custom 'Item 'grob-interface 'line-interface))))
         (b (make-grob-from-alist `((X-extent . (1 . 2)) (Y-extent . (3 . 4)) (vertical-skylines . #f) (horizontal-skylines . #t)
                                    (meta . ((name . Second) (classes . (Spanner)) (interfaces . ())
                                             (object-callbacks . ((elements . ,(lambda (g) 'made)) (plain . 7))))))))
         (c (make-grob-from-alist `((meta . ((name . 12) (classes . (Paper_column)) (interfaces . (grob-interface))))))))
    (t a b c (ly:grob-interfaces a) (ly:grob-interfaces b) (ly:grob-interfaces c))
    (t (ly:grob-property a 'thickness) (map car (car (ly:grob-alist-chain a))) (car (ly:grob-alist-chain b)))
    (t (ly:grob-object b 'plain) (ly:grob-object b 'elements) (ly:grob-object b 'elements) (ly:grob-object a 'elements 'none))
    (t (ly:item? a) (ly:spanner? b) (ly:item? c) (ly:item-get-column c) (eq? (ly:item-get-column c) c))
    (for-each ly:grob-suicide! (list a b c)))

  ;; ---- properties ----
  (let ((g (make-grob 'NoteHead))
        (count 0))
    (t (ly:grob-property g 'color) (ly:grob-property g 'color 'default) (ly:grob-property g 'parenthesis-friends))
    (ly:grob-set-property! g 'color "red")
    (set! (ly:grob-property g 'thickness) 2.5)
    (t (ly:grob-property g 'color 'default) (ly:grob-property g 'thickness) (ly:grob-property-data g 'thickness))
    (ly:grob-set-property! g 'color '())
    (t (ly:grob-property g 'color 'default) (ly:grob-property-data g 'color) (map car (car (ly:grob-alist-chain g))))
    ;; a callback runs once; its value replaces it
    (ly:grob-set-property! g 'staff-position (lambda (grob) (set! count (+ count 1)) (list count (eq? grob g))))
    (t (procedure? (ly:grob-property-data g 'staff-position)) count)
    (t (ly:grob-property g 'staff-position) (ly:grob-property g 'staff-position) count (ly:grob-property-data g 'staff-position))
    ;; a callback sees the marker while it runs
    (ly:grob-set-property! g 'avoid-slur (lambda (grob) (ly:grob-property-data grob 'avoid-slur)))
    (t (ly:grob-property g 'avoid-slur) (ly:grob-property-data g 'avoid-slur))
    ;; cyclic dependency
    (ly:grob-set-property! g 'direction (lambda (grob) (ly:grob-property grob 'direction)))
    (ly:expect-warning "cyclic dependency: calculation-in-progress encountered for NoteHead.direction")
    (t (ly:grob-property g 'direction) (ly:grob-property-data g 'direction))
    (ly:expect-warning "cyclic dependency: calculation-in-progress encountered for NoteHead.direction")
    (t (ly:grob-property g 'direction 'default))
    ;; two properties depending on each other
    (ly:grob-set-property! g 'positions (lambda (grob) (cons 1 (ly:grob-property grob 'padding))))
    (ly:grob-set-property! g 'padding (lambda (grob) (car (ly:grob-property grob 'positions))))
    (ly:expect-warning "cyclic dependency: calculation-in-progress encountered for NoteHead.positions")
    (t (try (lambda () (ly:grob-property g 'positions))))
    (ly:expect-warning "cyclic dependency: calculation-in-progress encountered for NoteHead.padding")
    (ly:expect-warning "cyclic dependency: calculation-in-progress encountered for NoteHead.positions")
    (t (ly:grob-property-data g 'positions) (ly:grob-property-data g 'padding) (ly:grob-property g 'padding) (ly:grob-property g 'positions))
    ;; a callback that throws leaves the marker behind
    (ly:grob-set-property! g 'font-size (lambda (grob) (throw 'oops 1)))
    (t (try (lambda () (ly:grob-property g 'font-size))) (ly:grob-property-data g 'font-size))
    (ly:expect-warning "cyclic dependency: calculation-in-progress encountered for NoteHead.font-size")
    (t (ly:grob-property g 'font-size))
    ;; unpure-pure containers: the unpure part counts
    (ly:grob-set-property! g 'Y-offset (ly:make-unpure-pure-container (lambda (grob) (set! count (+ count 10)) 1.5) (lambda (grob start end) 99)))
    (t (ly:grob-property g 'Y-offset) (ly:grob-property g 'Y-offset) count (ly:grob-property-data g 'Y-offset))
    (ly:grob-set-property! g 'Y-offset (ly:make-unpure-pure-container 4 5))
    (t (ly:grob-property g 'Y-offset) (ly:unpure-pure-container? (ly:grob-property-data g 'Y-offset)))
    ;; a callback returning a procedure or a container: stored as is
    (ly:grob-set-property! g 'X-offset (lambda (grob) (lambda (grob) 1)))
    (t (procedure? (ly:grob-property g 'X-offset)) (procedure? (ly:grob-property-data g 'X-offset)) (ly:grob-property g 'X-offset))
    ;; type checks of ly:grob-set-property!
    (ly:expect-warning "the property 'thickness' must be of type 'number', ignoring invalid value '\"thick\"'")
    (ly:grob-set-property! g 'thickness "thick")
    (ly:expect-warning "the property 'noSuchProperty' does not exist (perhaps a typing error)")
    (ly:grob-set-property! g 'noSuchProperty 1)
    (ly:grob-set-property! g 'direction #f)
    (ly:grob-set-property! g 'layer (lambda (grob) "not a number"))
    (ly:expect-warning "the property 'Y-extent' must be of type 'pair of numbers', ignoring invalid value '1'")
    (ly:grob-set-property! g 'Y-extent (ly:make-unpure-pure-container 1 2))
    (t (ly:grob-property g 'thickness) (ly:grob-property g 'noSuchProperty) (ly:grob-property g 'direction 'default) (ly:grob-property g 'layer))
    (t (try (lambda () (ly:grob-set-property! g "thickness" 1))) (try (lambda () (ly:grob-set-property! 1 'thickness 1)))
       (try (lambda () (ly:grob-property g "thickness"))) (try (lambda () (ly:grob-property-data 'g 'thickness))))
    ;; nested properties
    (ly:grob-set-nested-property! g '(details region-size) 4)
    (ly:grob-set-nested-property! g '(details free-head-distance) 0.3)
    (ly:grob-set-nested-property! g '(bound-details left padding) 1)
    (ly:grob-set-nested-property! g '(bound-details left padding) 2)
    (ly:grob-set-nested-property! g '(thickness) 7)
    (t (ly:grob-property g 'details) (ly:grob-property g 'bound-details) (ly:grob-property g 'thickness))
    (t (try (lambda () (ly:grob-set-nested-property! g 'thickness 1))) (try (lambda () (ly:grob-set-nested-property! g '(a 2) 1)))
       (try (lambda () (ly:grob-set-nested-property! g '() 1))))
    (ly:grob-suicide! g))

  ;; ---- objects ----
  (let ((g (make-grob 'NoteHead))
        (h (make-grob 'Stem))
        (count 0))
    (t (ly:grob-object g 'stem) (ly:grob-object g 'stem 'none) (ly:grob-object g 'stem #f))
    (ly:grob-set-object! g 'stem h)
    (set! (ly:grob-object g 'dot) 'anything)
    (t (ly:grob-object g 'stem) (ly:grob-object g 'dot) (ly:grob-property g 'stem) (ly:grob-property g 'dot))
    (ly:grob-set-object! g 'rest (lambda (grob) (set! count (+ count 1)) (list 'computed count)))
    (t (ly:grob-object g 'rest) (ly:grob-object g 'rest) count)
    (ly:grob-set-object! g 'tie (lambda (grob) (ly:grob-object grob 'tie)))
    (t (ly:grob-object g 'tie) (ly:grob-object g 'tie))
    (ly:grob-set-object! g 'beam '())
    (t (ly:grob-object g 'beam 'none))
    (t (try (lambda () (ly:grob-object g "stem"))) (try (lambda () (ly:grob-set-object! g 1 2))))
    ;; pointer groups and grob arrays
    (ly:pointer-group-interface::add-grob g 'elements h)
    (ly:pointer-group-interface::add-grob g 'elements g)
    (ly:pointer-group-interface::add-grob g 'elements h)
    (let ((arr (ly:grob-object g 'elements)))
      (t (ly:grob-array? arr) (ly:grob-array? (list h)) (ly:grob-array-length arr) arr)
      (t (ly:grob-array-ref arr 0) (ly:grob-array-ref arr 1) (eq? (ly:grob-array-ref arr 2) h) (ly:grob-array->list arr))
      (t (try (lambda () (ly:grob-array-ref arr 3))) (try (lambda () (ly:grob-array-ref arr -1)))
         (try (lambda () (ly:grob-array-ref arr 1.0))) (try (lambda () (ly:grob-array-ref arr 'x)))
         (try (lambda () (ly:grob-array-ref (list h) 0))) (try (lambda () (ly:grob-array-length 1))))
      (t (ly:grob-array-filter (lambda (x) (eq? x h)) arr) (ly:grob-array-filter (lambda (x) #f) arr)
         (ly:grob-array-length (ly:grob-array-filter ly:item? arr)))
      (t (try (lambda () (ly:grob-array-filter 1 arr))) (try (lambda () (ly:grob-array-filter (lambda (x) (throw 'stop x)) arr))))
      (ly:pointer-group-interface::add-grob g 'elements g)
      (t (ly:grob-array-length arr) (eq? arr (ly:grob-object g 'elements))))
    (let ((arr (ly:grob-list->grob-array (list g h g))))
      (t arr (ly:grob-array-length arr) (ly:grob-array->list arr) (ly:grob-array-length (ly:grob-list->grob-array '()))))
    (ly:expect-warning "ly:grob-list->grob-array encountered a non-grob object")
    (ly:expect-warning "ly:grob-list->grob-array expected a list")
    (t (ly:grob-list->grob-array (cons g (cons 1 h))))
    (ly:expect-warning "ly:grob-list->grob-array expected a list")
    (t (ly:grob-list->grob-array 5))
    ;; a non-array in the way is replaced
    (ly:grob-set-object! g 'side-support-elements 'junk)
    (ly:pointer-group-interface::add-grob g 'side-support-elements h)
    (t (ly:grob-object g 'side-support-elements))
    (t (try (lambda () (ly:pointer-group-interface::add-grob g 'elements 1)))
       (try (lambda () (ly:pointer-group-interface::add-grob g "elements" h))))
    (for-each ly:grob-suicide! (list g h)))

  ;; ---- death ----
  (let ((g (make-grob 'NoteHead))
        (h (make-grob 'Slur))
        (p (make-grob 'NoteColumn)))
    (ly:grob-set-property! g 'cause h)
    (ly:grob-set-property! g 'color "blue")
    (ly:grob-set-object! g 'stem h)
    (ly:grob-set-parent! g 0 p)
    (ly:grob-translate-axis! g 2 0)
    (ly:grob-suicide! g)
    (t g (ly:grob? g) (ly:item? g) (ly:grob-interfaces g) (ly:grob-basic-properties g) (ly:grob-alist-chain g))
    (t (ly:grob-property g 'color) (ly:grob-property g 'cause) (ly:grob-object g 'stem) (ly:grob-parent g 0))
    (ly:grob-set-property! g 'color "green")
    (ly:grob-set-object! g 'stem h)
    (t (ly:grob-property g 'color) (ly:grob-object g 'stem) (ly:grob-property-data g 'X-extent))
    ;; the offset is forgotten, the parent is not
    (t (ly:grob-relative-coordinate g p 0) (ly:grob-extent g p 0))
    (ly:grob-suicide! g)
    (ly:grob-suicide! h)
    (t h (ly:spanner? h) (ly:spanner-bound h -1) (ly:spanner-broken-into h))
    (ly:grob-suicide! p))

  ;; ---- internal type checking ----
  (let ((g (make-grob 'NoteHead)))
    (ly:set-option 'check-internal-types #t)
    (ly:expect-warning "Grob `NoteHead' has no interface for property `dash-period'")
    (ly:grob-set-property! g 'dash-period 1.0)
    (ly:grob-set-property! g 'color "red")
    (ly:grob-set-property! g 'layer (lambda (grob) "not a number"))
    (ly:expect-warning "the property 'layer' must be of type 'integer', ignoring invalid value '\"not a number\"'")
    (t (ly:grob-property g 'layer) (ly:grob-property g 'dash-period) (ly:grob-property g 'parenthesis-friends) (ly:grob-property g 'stencil-is-not-a-property))
    (ly:set-option 'check-internal-types #f)
    (ly:grob-suicide! g))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory grob-tests)
