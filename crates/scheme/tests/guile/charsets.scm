;;; Character sets (SRFI-14).

(use-modules (srfi srfi-13) (srfi srfi-14))

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; The key of the error an expression raises.
(define-syntax err
  (syntax-rules ()
    ((_ expr) (catch #t (lambda () expr) (lambda (key . args) key)))))

(define abc (char-set #\a #\b #\c))
(define (code-sum cs) (char-set-fold (lambda (c acc) (+ acc (char->integer c))) 0 cs))
(define (numbers from to step) (if (>= from to) '() (cons from (numbers (+ from step) to step))))

;; ---- construction and printing
(t (char-set) (char-set #\a) (char-set #\a #\c #\b #\x #\space #\newline) (char-set #\a #\a #\a) (char-set #\z #\y #\b #\a))
(t (char-set #\" #\\ #\x7f #\λ #\ï #\é #\x3bb #\x3bc #\x3bd) (char-set #\0 #\9 #\1 #\8 #\A))
(display (char-set #\a #\b #\" #\space)) (newline)
(t (char-set? abc) (char-set? char-set:digit) (char-set? 1) (char-set? "abc") (char-set? #\a) (err (char-set 1)) (err (char-set #\a "b")))
(t (list->char-set '()) (list->char-set '(#\a #\b)) (list->char-set '(#\b #\a #\b)) (list->char-set '(#\a #\b) (char-set #\z)) (err (list->char-set '(#\a 1))) (err (list->char-set '(#\a) 1)))
(t (string->char-set "") (string->char-set "hello") (string->char-set "hello" (char-set #\z)) (string->char-set "naïve λ") (err (string->char-set 1)) (err (string->char-set "hello" 1)))
(t (->char-set "abc") (->char-set #\a) (->char-set abc) (eq? abc (->char-set abc)) (err (->char-set 1)))
(t (ucs-range->char-set 65 70) (ucs-range->char-set 65 66) (ucs-range->char-set 65 70 #t) (ucs-range->char-set 65 70 #f (char-set #\z)) (ucs-range->char-set 955 960))
(t (err (ucs-range->char-set 65 65)) (err (ucs-range->char-set 70 65)) (err (ucs-range->char-set #x10FFFF #x110002 #t)) (err (ucs-range->char-set #xD700 #xE001 #t)) (err (ucs-range->char-set 'a 70)))
(t (char-set-size (ucs-range->char-set #xD700 #xE001)) (char-set-size (ucs-range->char-set 0 #x110000)) (char-set-size (ucs-range->char-set #x10FFF0 #x120000 #f)) (char-set-size (ucs-range->char-set #xD800 #xD900)))
(t (char-set-copy abc) (eq? abc (char-set-copy abc)) (char-set= abc (char-set-copy abc)) (equal? abc (char-set-copy abc)) (eqv? abc abc) (equal? abc abc))
(t (list->char-set (map integer->char (numbers 100 200 2))) (list->char-set (map integer->char (numbers 100 202 2))))
(t (char-set-unfold null? car cdr '(#\a #\b)) (char-set-unfold null? car cdr '(#\a) (char-set #\z)) (char-set-unfold (lambda (n) (> n 70)) integer->char (lambda (n) (+ n 2)) 65) (err (char-set-unfold null? car cdr '(1))))

;; ---- queries
(t (char-set-contains? abc #\a) (char-set-contains? abc #\d) (char-set-contains? abc #\λ) (char-set-contains? (char-set #\λ) #\λ) (char-set-contains? (char-set) #\a))
(t (err (char-set-contains? abc 1)) (err (char-set-contains? 1 #\a)) (err (char-set-contains? "abc" #\a)))
(t (char-set-size (char-set)) (char-set-size abc) (char-set-size (char-set #\a #\a)) (char-set-size (string->char-set "naïve λ")) (err (char-set-size 1)))
(t (char-set->list (char-set)) (char-set->list (char-set #\c #\a #\b)) (char-set->list (char-set #\λ #\a #\Z #\0)) (err (char-set->list 1)))
(t (char-set->string (char-set)) (char-set->string (char-set #\c #\a #\b)) (char-set->string (string->char-set "naïve λ")) (err (char-set->string "abc")))
(t (char-set-count char-alphabetic? (char-set #\c #\a #\1)) (char-set-count char-numeric? abc) (char-set-count (lambda (c) #t) (char-set)) (err (char-set-count 1 abc)))
(t (char-set-hash (char-set)) (char-set-hash (char-set #\a)) (char-set-hash (char-set #\a) 10) (char-set-hash abc) (char-set-hash abc 7) (char-set-hash (char-set #\λ #\a)) (char-set-hash abc 0))
(t (char-set-hash char-set:hex-digit) (char-set-hash char-set:ascii) (char-set-hash char-set:digit 1000) (= (char-set-hash abc) (char-set-hash (char-set #\c #\b #\a))))

;; ---- iteration
(t (char-set-fold cons '() (char-set #\c #\a #\b)) (char-set-fold cons 'init (char-set)) (char-set-fold (lambda (c n) (+ n 1)) 0 char-set:digit))
(let ((acc '()))
  (t (char-set-for-each (lambda (c) (set! acc (cons c acc))) (char-set #\c #\a #\b)) acc))
(t (char-set-map char-upcase abc) (char-set-map (lambda (c) #\x) abc) (char-set-map char-upcase (char-set)) (err (char-set-map (lambda (c) 1) abc)) (err (char-set-map char-upcase 1)))
(t (char-set-filter char-alphabetic? (char-set #\c #\a #\1)) (char-set-filter char-alphabetic? (char-set #\c #\a #\1) (char-set #\9)) (char-set-filter char-numeric? abc) (err (char-set-filter 1 abc)))
(t (char-set-any (lambda (c) (and (char=? c #\b) 42)) abc) (char-set-any char-numeric? abc) (char-set-any char-numeric? (char-set)) (err (char-set-any 1 abc)))
(t (char-set-every (lambda (c) (and (char-alphabetic? c) 42)) abc) (char-set-every char-numeric? (char-set #\1 #\a)) (char-set-every char-numeric? (char-set)) (err (char-set-every char-numeric? 1)))
(let* ((cs (char-set #\a #\b #\x #\λ)) (cursor (char-set-cursor cs)))
  (let loop ((acc '()))
    (if (end-of-char-set? cursor)
        (t (reverse acc) cursor)
        (let ((c (char-set-ref cs cursor)))
          (char-set-cursor-next cs cursor)
          (loop (cons c acc))))))
(let* ((cs (char-set #\a #\b #\x)) (cursor (char-set-cursor cs)))
  (t cursor (char-set-ref cs cursor) (eq? cursor (char-set-cursor-next cs cursor)) cursor (char-set-ref cs cursor))
  (char-set-cursor-next cs cursor)
  (t cursor (end-of-char-set? cursor))
  (char-set-cursor-next cs cursor)
  (t cursor (end-of-char-set? cursor) (err (char-set-cursor-next cs cursor)) (err (char-set-ref cs cursor))))
(t (end-of-char-set? (char-set-cursor (char-set))) (err (char-set-ref (char-set) (char-set-cursor (char-set)))) (err (end-of-char-set? 1)) (err (char-set-ref abc 1)) (err (char-set-cursor 1)))

;; ---- comparison
(t (char-set=) (char-set= abc) (char-set= abc (char-set #\c #\b #\a)) (char-set= abc abc (char-set #\a #\b)) (char-set= (char-set) (char-set)) (err (char-set= abc 1)))
(t (char-set<=) (char-set<= abc) (char-set<= (char-set #\a) abc) (char-set<= abc (char-set #\a)) (char-set<= (char-set) abc char-set:letter) (char-set<= abc abc) (char-set<= char-set:digit char-set:letter+digit char-set:graphic) (err (char-set<= 1 abc)))

;; ---- set algebra
(t (char-set-adjoin abc #\z #\y) (char-set-adjoin abc #\a) (char-set-adjoin abc) (char-set-adjoin (char-set) #\λ) abc (err (char-set-adjoin abc 1)) (err (char-set-adjoin 1 #\a)))
(t (char-set-delete abc #\b #\x) (char-set-delete abc #\a #\b #\c) (char-set-delete abc) (char-set-delete (char-set) #\a) abc (err (char-set-delete abc "a")))
(t (char-set-union) (char-set-union abc) (char-set-union abc (char-set #\b #\d)) (char-set-union abc (char-set #\x) (char-set #\λ)) (char-set-union (char-set) (char-set)) (err (char-set-union abc 1)))
(t (char-set-intersection) (char-set-intersection abc) (char-set-intersection abc (char-set #\b #\d)) (char-set-intersection abc (char-set #\b #\c) (char-set #\c)) (char-set-intersection abc (char-set #\x)) (char-set-intersection abc char-set:letter))
(t (char-set-difference abc) (char-set-difference abc (char-set #\b)) (char-set-difference abc (char-set #\b) (char-set #\c #\x)) (char-set-difference abc abc) (char-set-difference abc char-set:digit) (err (char-set-difference)))
(t (char-set-xor) (char-set-xor abc) (char-set-xor abc (char-set #\b #\d)) (char-set-xor abc (char-set #\b #\d) (char-set #\a #\b)) (char-set-xor abc abc))
(t (char-set-size (char-set-complement abc)) (char-set-size (char-set-complement (char-set))) (char-set-size (char-set-complement char-set:whitespace)) (char-set-size (char-set-complement char-set:letter)))
(t (char-set-contains? (char-set-complement abc) #\a) (char-set-contains? (char-set-complement abc) #\d) (char-set-contains? (char-set-complement abc) #\λ) (char-set-contains? (char-set-complement char-set:ascii) #\a))
(t (char-set-intersection char-set:ascii (char-set-complement char-set:letter+digit) char-set:graphic))
(t (char-set-intersection (char-set-complement char-set:whitespace) (ucs-range->char-set 0 40)))
(t (char-set-difference (ucs-range->char-set 32 127) char-set:letter+digit char-set:punctuation))
(t (char-set-union char-set:hex-digit (char-set #\g #\G)) (char-set-xor char-set:hex-digit char-set:digit) (char-set-difference char-set:hex-digit char-set:letter))
(t (char-set-size (char-set-difference char-set:full abc)) (char-set-size (char-set-xor char-set:full char-set:ascii)) (char-set-size (char-set-intersection char-set:full char-set:letter)))
(t (char-set<= abc (char-set-complement char-set:digit)) (char-set= (char-set-complement char-set:empty) char-set:full) (char-set-size (char-set-union char-set:letter char-set:digit)))

;; ---- linear-update variants
(let ((cs (char-set #\a #\b)))
  (t (char-set-adjoin! cs #\z) cs (eq? cs (char-set-adjoin! cs #\y)) cs)
  (t (char-set-delete! cs #\a #\y) cs (eq? cs (char-set-delete! cs #\q)))
  (t (char-set-contains? cs #\z) (char-set-contains? cs #\a) (char-set-size cs)))
(let ((cs (char-set #\a #\b)))
  (t (char-set-union! cs (char-set #\z)) (char-set-intersection! cs (char-set #\a)) (char-set-difference! cs (char-set #\a)) (char-set-xor! cs (char-set #\a #\z)) (char-set-size (char-set-complement! cs)) cs))
(let ((cs (char-set #\a #\b)))
  (t (list->char-set! '(#\x) cs) cs)
  (t (string->char-set! "yz" cs) cs)
  (t (ucs-range->char-set! 65 67 #t cs) cs)
  (t (char-set-filter! char-numeric? (char-set #\1 #\q) cs) cs)
  (t (char-set-unfold! null? car cdr '(#\2) cs) cs))
(t (err (char-set-adjoin! char-set:digit #\a)) (err (char-set-delete! char-set:letter #\a)) (err (list->char-set! '(#\a) char-set:empty)) (err (string->char-set! "a" char-set:ascii)))
(t (char-set-adjoin! (char-set-copy char-set:hex-digit) #\z) (char-set-adjoin (char-set-union char-set:hex-digit) #\z) (char-set-delete char-set:hex-digit #\a #\A))

;; ---- standard sets
(t char-set:hex-digit char-set:ascii char-set:empty char-set:title-case)
(t char-set:digit)
(define standard
  (list char-set:lower-case char-set:upper-case char-set:title-case char-set:letter char-set:digit char-set:letter+digit
        char-set:graphic char-set:printing char-set:whitespace char-set:blank char-set:iso-control char-set:punctuation
        char-set:symbol char-set:hex-digit char-set:ascii char-set:empty char-set:designated char-set:full))
(t (map char-set-size standard))
(t (map code-sum (list char-set:lower-case char-set:upper-case char-set:title-case char-set:letter char-set:digit char-set:letter+digit)))
(t (map code-sum (list char-set:graphic char-set:printing char-set:whitespace char-set:blank char-set:iso-control char-set:punctuation)))
(t (map code-sum (list char-set:symbol char-set:hex-digit char-set:ascii char-set:empty char-set:designated)))
(t (map (lambda (cs) (map (lambda (c) (char-set-contains? cs c)) (string->list "aZ5 _+-.(λΛǅ½٣€") )) standard))
(t (map (lambda (cs) (map (lambda (c) (char-set-contains? cs c)) (list #\nul #\tab #\newline #\x7f #\x85 #\xa0 #\xad #\x2028 #\x3000 #\xFEFF #\x1F600 #\x10FFFF))) standard))
(t (char-set-contains? char-set:letter #\λ) (char-set-contains? char-set:symbol #\+) (char-set-contains? char-set:punctuation #\+) (char-set-contains? char-set:punctuation #\!))
(t (string-tokenize "hello, wörld! λx.y" char-set:letter) (string-index "abc 123" char-set:digit) (string-trim-both "\t  hi \n" char-set:whitespace) (string-filter char-set:punctuation "a.b,c!") (string-delete char-set:upper-case "aBcD"))
(t (string-count "The Quick Brown Fox" char-set:upper-case) (string-skip "    x" char-set:blank) (string-any char-set:digit "abc1") (string-every char-set:letter "abcλ") (string-split "a-b_c d" char-set:punctuation))
