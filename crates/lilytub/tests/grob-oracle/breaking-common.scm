;;; A set of grobs made from plain alists, linked to each other across a
;;; line break, and a report on what line breaking makes of them.
;;;
;;; Loaded by breaking.ly, where a Scheme engraver adds the grobs to a real
;;; score (LilyPond), and by the unit tests of crates/lilytub/src/grob,
;;; which put them into a hand-made system with the same columns and run
;;; LilyTub's break processing on it.  Both print the same report.

(define breaking-originals '())
(define breaking-log '())

(define (breaking-log! kind)
  (lambda (grob) (set! breaking-log (cons (cons kind grob) breaking-log)) '()))

;; make-grob takes a property alist.  Every grob logs the callbacks that
;; System::pre_processing and break substitution trigger.
(define (breaking-make make-grob name class . props)
  (let ((grob (make-grob
               (append props
                       `((before-line-breaking . ,(breaking-log! 'before))
                         (springs-and-rods . ,(breaking-log! 'springs))
                         (after-line-breaking . ,(breaking-log! 'after))
                         (meta . ((name . ,name) (classes . (,class)) (interfaces . (grob-interface)))))))))
    (set! breaking-originals (append breaking-originals (list (cons name grob))))
    grob))

(define (breaking-ref name) (assq-ref breaking-originals name))

;; First time step: `musical` is the musical column (rank 1).
(define (breaking-step-0 make-grob command musical)
  (let ((a (breaking-make make-grob 'A 'Item))
        (s (breaking-make make-grob 'S 'Spanner))
        (w (breaking-make make-grob 'W 'Spanner)))
    (ly:grob-set-parent! a 0 musical)
    (ly:spanner-set-bound! s -1 a)
    ;; W stays on the first line
    (ly:spanner-set-bound! w -1 a)
    (ly:spanner-set-bound! w 1 a)
    (for-each (lambda (name) (ly:grob-set-parent! (breaking-make make-grob name 'Item) 0 musical)) '(F1 F2 F3 F4))))

;; Second time step: `command` is the column at which the line is broken
;; (rank 2), `musical` the one after it (rank 3).
(define (breaking-step-1 make-grob command musical)
  (let ((a (breaking-ref 'A))
        (s (breaking-ref 'S))
        (b (breaking-make make-grob 'B 'Item '(break-visibility . #(#t #f #f))))
        (v (breaking-make make-grob 'V 'Item '(break-visibility . #(#t #t #t))))
        (n (breaking-make make-grob 'N 'Item '(break-visibility . #(#f #f #t))))
        (plain (breaking-make make-grob 'P 'Item))
        (child (breaking-make make-grob 'K 'Item))
        (z (breaking-make make-grob 'Z 'Item))
        (u (breaking-make make-grob 'U 'Spanner))
        (inner (breaking-make make-grob 'I 'Spanner))
        (lonely (breaking-make make-grob 'L 'Spanner)))
    (for-each (lambda (item) (ly:grob-set-parent! item 0 command)) (list b v n plain))
    ;; K hangs on a breakable item
    (ly:grob-set-parent! child 0 v)
    (ly:grob-set-parent! child 1 v)
    (ly:grob-set-parent! z 0 musical)
    (ly:spanner-set-bound! s 1 z)
    ;; U starts and ends on the same breakable item
    (ly:spanner-set-bound! u -1 v)
    (ly:spanner-set-bound! u 1 v)
    ;; I has S as its parent on both axes and the same bounds
    (ly:grob-set-parent! inner 0 s)
    (ly:grob-set-parent! inner 1 s)
    (ly:spanner-set-bound! inner -1 a)
    (ly:spanner-set-bound! inner 1 z)
    ;; L has a left bound only
    (ly:spanner-set-bound! lonely -1 z)
    ;; links
    (for-each (lambda (grob) (ly:pointer-group-interface::add-grob s 'elements grob)) (list a b v n z u s))
    (ly:grob-set-object! s 'thing b)
    (ly:grob-set-object! s 'number 7)
    (ly:grob-set-object! a 'peer z)
    (ly:grob-set-object! a 'spanner s)
    (ly:grob-set-object! a 'list (list a z (cons s 'tail) (vector b z)))
    (ly:grob-set-object! b 'spanner s)
    (ly:grob-set-object! b 'neighbours (list v n plain a z))
    (ly:grob-set-object! z 'spanners (ly:grob-list->grob-array (list s u inner)))
    (ly:grob-set-object! v 'self v)
    (ly:grob-set-object! inner 'outer s)))

;; ---- the report ----

(define (breaking-report root)
  (let* ((systems (ly:spanner-broken-into root))
         (index-of (lambda (x lst)
                     (let loop ((l lst) (i 0)) (cond ((null? l) #f) ((eq? (car l) x) i) (else (loop (cdr l) (+ i 1)))))))
         (original-name (lambda (g)
                          (let loop ((l breaking-originals))
                            (cond ((null? l) #f) ((eq? (cdar l) (ly:grob-original g)) (caar l)) (else (loop (cdr l)))))))
         (tag #f)
         (value #f))
    ;; A grob as (name piece live? system): `piece` is the break direction
    ;; of an item, and for a spanner the index of the piece or `orig`.
    (set! tag
          (lambda (g)
            (cond
             ((not (ly:grob? g)) g)
             ((index-of g systems) => (lambda (i) (list 'system i)))
             ((eq? g root) 'root-system)
             ((and (ly:item? g) (eq? (ly:item-get-column g) g))
              (list 'column (car (ly:grob-spanned-column-rank-interval g)) (ly:item-break-dir g)))
             (else
              (list (original-name g)
                    (if (ly:item? g)
                        (ly:item-break-dir g)
                        (or (index-of g (ly:spanner-broken-into (ly:grob-original g))) 'orig))
                    (if (pair? (ly:grob-interfaces g)) 'live 'dead)
                    (let ((sys (ly:grob-system g))) (if (null? sys) #f (index-of sys systems))))))))
    (set! value
          (lambda (v)
            (cond ((ly:grob? v) (tag v))
                  ((ly:grob-array? v) (cons 'array (map tag (ly:grob-array->list v))))
                  ((pair? v) (cons (value (car v)) (value (cdr v))))
                  ((vector? v) (list->vector (map value (vector->list v))))
                  (else v))))
    (let* ((show (lambda items (for-each (lambda (x) (write x) (display " ")) items) (newline)))
           (mine? (lambda (g) (and (original-name g) #t)))
           (objects (lambda (g)
                      (filter-map (lambda (key)
                                    (let ((v (ly:grob-object g key 'unset)))
                                      (and (not (eq? v 'unset)) (list key (value v)))))
                                  '(elements thing number peer spanner list neighbours spanners self outer))))
           (describe (lambda (g)
                       (show '- (tag g) 'parents (value (ly:grob-parent g 0)) (value (ly:grob-parent g 1))
                             'ranks (ly:grob-spanned-column-rank-interval g))
                       (if (ly:spanner? g)
                           (show '-- 'bounds (value (ly:spanner-bound g -1)) (value (ly:spanner-bound g 1))
                                 'neighbors (value (ly:spanner-broken-neighbor g -1)) (value (ly:spanner-broken-neighbor g 1))))
                       (show '-- 'objects (objects g)))))
      (show 'systems (length systems) 'root (if (pair? (ly:grob-interfaces root)) 'live 'dead))
      (for-each
       (lambda (system)
         (show (tag system) 'ranks (ly:grob-spanned-column-rank-interval system)
               'bounds (value (ly:spanner-bound system -1)) (value (ly:spanner-bound system 1)))
         (for-each describe (filter mine? (ly:grob-array->list (ly:grob-object system 'all-elements)))))
       systems)
      (show 'originals)
      (for-each (lambda (entry)
                  (let ((g (cdr entry)))
                    (describe g)
                    (if (ly:spanner? g) (show '-- 'pieces (map tag (ly:spanner-broken-into g))))))
                breaking-originals)
      (for-each (lambda (kind)
                  (show kind (map (lambda (entry) (tag (cdr entry)))
                                  (filter (lambda (entry) (eq? (car entry) kind)) (reverse breaking-log)))))
                '(before springs after)))))
