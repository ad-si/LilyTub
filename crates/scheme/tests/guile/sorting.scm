;;; Sorting: results, and the sequence of predicate calls, which shows
;;; the algorithm (libguile/sort.c, quicksort.i.c).
(define (t . xs) (for-each (lambda (x) (write x) (display " ")) xs) (newline))
(define (try thunk) (catch #t thunk (lambda (key . args) (cons key args))))

;; A predicate comparing the cars of pairs, logging the cdrs it compares.
(define calls '())
(define (logged-less a b) (set! calls (cons (cons (cdr a) (cdr b)) calls)) (< (car a) (car b)))
(define (run name proc data)
  (set! calls '())
  (let ((result (proc data logged-less)))
    (t name result (length calls))
    (t (reverse calls))))

;; Keys with many duplicates; the cdr tells elements apart.
(define (data keys) (let loop ((ks keys) (i 0) (out '())) (if (null? ks) (reverse out) (loop (cdr ks) (1+ i) (cons (cons (car ks) i) out)))))
(define seed 12345)
(define (rand n) (set! seed (modulo (+ (* seed 1103515245) 12345) 2147483648)) (modulo (quotient seed 65536) n))
(define (random-keys n range) (let loop ((i 0) (out '())) (if (= i n) out (loop (1+ i) (cons (rand range) out)))))

(for-each
 (lambda (keys)
   (run 'sort (lambda (d l) (sort d l)) (data keys))
   (run 'sort-vector (lambda (d l) (sort (list->vector d) l)) (data keys))
   (run 'sort!-vector (lambda (d l) (let ((v (list->vector d))) (sort! v l) v)) (data keys))
   (run 'stable-sort (lambda (d l) (stable-sort d l)) (data keys))
   (run 'stable-sort-vector (lambda (d l) (stable-sort (list->vector d) l)) (data keys))
   (run 'stable-sort!-vector (lambda (d l) (let ((v (list->vector d))) (stable-sort! v l) v)) (data keys))
   (run 'sort-list (lambda (d l) (sort-list d l)) (data keys))
   (run 'sorted? (lambda (d l) (sorted? d l)) (data keys))
   (run 'sorted?-vector (lambda (d l) (sorted? (list->vector d) l)) (data keys)))
 (list '() '(1) '(2 1) '(1 1) '(3 1 2) '(1 2 3 4 5) '(5 4 3 2 1) '(2 2 1 1 3 3)
       '(1 1 1 1 1 1 1 1) '(4 1 3 1 2 0 2 5 3 1 0)
       (random-keys 20 3) (random-keys 37 10) (random-keys 64 5) (random-keys 100 1000)))

;; sort! on a list relinks its pairs: the old head may end up anywhere.
(let* ((l (list 3 1 2 5 4)) (r (sort! l <)))
  (t r l (eq? r l)))
(let* ((l (list 2 1)) (r (sort! l <)))
  (t r l (eq? r l)))
(let* ((l (list 3 1 2)) (r (sort-list! l <)))
  (t r l))

;; restricted-vector-sort!
(let ((v (vector 9 8 7 6 5 4 3 2 1 0)))
  (restricted-vector-sort! v < 2 8)
  (t v))
(let ((v (vector 9 8 7 6 5 4 3 2 1 0)))
  (t (try (lambda () (restricted-vector-sort! v < 7 10))) v))
(let ((v (vector 0 1 2 3 4 5 9 8 7 6)))
  (t (try (lambda () (restricted-vector-sort! v < 6 10))) v))

;; merge
(t (merge '(1 3 5) '(2 3 4) <) (merge '() '(1) <) (merge '(1) '() <))
(let* ((a (list 1 4)) (b (list 2 3)) (m (merge! a b <))) (t m a b))

;; errors and buggy predicates
(t (try (lambda () (sort! '(1 . 2) <))) (try (lambda () (sort 5 <))) (try (lambda () (stable-sort 5 <))))
(t (try (lambda () (sort-list (vector 1) <))) (try (lambda () (merge '(1 . 2) (list 1) <))))
(t (try (lambda () (sorted? 5 <))) (try (lambda () (sorted? '(1 . 2) <))))
(t (stable-sort '() <) (stable-sort (vector) <) (sort (vector) <) (sort '() <))
(t (try (lambda () (restricted-vector-sort! (vector 3 2 1) < 0 4)))
   (try (lambda () (restricted-vector-sort! (vector 3 2 1) < -1 2))))
(t (sort (list 3 1 2) (lambda (a b) #t)))
(t (try (lambda () (sort (vector 3 1 2 5 4 7 6 9 8) (lambda (a b) #t)))))
(t (try (lambda () (sort! (vector 3 1 2) (lambda (a b) #t)))))
(t (try (lambda () (sort (list 3 1 2) (lambda (a b) (error "boom"))))))
