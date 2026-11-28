;;; Printing numbers in every radix and reading numeric literals.

(define (show . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key args))))

;; number->string: shortest digits, positional and scientific notation
(for-each
 (lambda (radix)
   (for-each
    (lambda (k)
      (for-each (lambda (m)
                  (let ((x (* m (expt (exact->inexact radix) k))))
                    (show radix k m (number->string x radix))))
                '(1 1.5 1.0000001 3.25 0.1)))
    '(-300 -8 -5 -4 -3 -2 -1 1 2 3 4 5 6 7 8 9 10 11 15 16 17 20 21 22 23 25 30 300)))
 '(2 3 7 8 10 16 36))

(for-each (lambda (x)
            (show (number->string x) (number->string x 2) (number->string x 16)))
          (list 0.0 -0.0 +inf.0 -inf.0 +nan.0 5e-324 2.2250738585072014e-308 1.7976931348623157e308
                0.1 1/3 -255 (expt 2 70) 1+2i 1.5-0.0i -0.0+inf.0i +nan.0-1i
                ;; a tie between two shortest candidates
                2138389708628431.25))

(define seed 777)
(define (random-double)
  (set! seed (modulo (+ (* seed 6364136223846793005) 1442695040888963407) (expt 2 64)))
  (let ((e (- (modulo (quotient seed 4096) 2046) 1022))
        (m (+ 1 (/ (modulo seed 4096) 4096.0))))
    (* (if (odd? (quotient seed 8388608)) -1 1) m (expt 2.0 e))))
(do ((i 0 (+ i 1))) ((= i 300))
  (let ((x (random-double)))
    (show x (number->string x 2) (number->string x 3) (number->string x 16) (string->number (number->string x)))))

(show (try (lambda () (number->string 10 37))) (try (lambda () (number->string 10 1)))
      (try (lambda () (number->string 'a))) (try (lambda () (number->string 10 'a)))
      (try (lambda () (number->string 10 2.0))))

;; string->number
(for-each
 (lambda (s) (show s '=> (try (lambda () (string->number s)))))
 '("1/0" "-1/0" "0/0" "1/2" "-1/2" "+1/2" "1/-2" "#e1e400" "1e400" "-1e400" "1e-400" "1e-324" "1e308"
   "+nan.0" "-nan.0" "+NaN.0" "+nan.00" "+nan.1" "+inf.0" "-inf.0" "+INF.0" "inf.0" "nan.0" "+ian.0"
   "#e+inf.0" "#e+nan.0" "#i1/0" "#i-1/0"
   "1.0+0.0i" "1+0i" "1+0.0i" "1.0+0i" "1-0i" "1-0.0i" "+i" "-i" "i" "+2i" "1+i" "1-i" "0+i" "#e1.5+2.5i"
   "#i1+2i" "1/2+3/4i" "1e2+1e3i" "+inf.0i" "-inf.0i" "+nan.0i" "1+inf.0i" "1-nan.0i" "+inf.0+inf.0i"
   "1@0" "1@1" "2@1.5" "1.0@0" "1@0.0" "#e1@1" "1@+inf.0" "0@+inf.0" "0.0@+nan.0" "1@-1" "-1@1" "1@"
   "#e1.5" "#e1.2" "#e0.1" "#e1.5e2" "#e1.5e-2" "#i3/4" "#x-ff" "#X1F" "#xFF" "#xff/a" "#e#x10" "#x#e10"
   "#x#x10" "#e#e1" "#b101" "#b102" "#o777" "#o8" "#d10" "#d1.5" "#x1e2" "#b1/11" "#b1.1" "#x1.8" "#x"
   "1.5e" "1.e2" "1." "1.5E3" ".5" "." "+.5" "-.5e-2" "1e+2" "1e-2" "1E-2" "1d2" "1s2" "1f2" "1l2"
   "1#" "1#.#" "#e1#" "1#.5" "1/3#" "1/2e2" "1/2.0" "1.5/2" "--1" "+-1" "1+" "1-" "1+2" "1i" "1+2j"
   "12345678901234567890" "-12345678901234567890" "123456789012345678901234567890.5"
   "0.000000000000000000000000000001" "4.9e-324" "2.4703282292062327e-324" "2.4703282292062328e-324"
   "1.7976931348623157e308" "1.7976931348623158e308" "1.7976931348623159e308" "0.1" "0.30000000000000004"
   "9007199254740993" "9007199254740993.0" "-0" "-0.0" "+0.0" "00012" "0x10" "1_000" " 1" "1 " ""
   "1e9999999999999999999" "1e-9999999999999999999" "#e1e100" "#e1.0e-5"))

(for-each
 (lambda (s)
   (show s (map (lambda (r) (try (lambda () (string->number s r)))) '(2 8 16 36 37))))
 '("ff" "FF" "1.5" "-10" "1/a" "z" "10" "{"))
(show (try (lambda () (string->number "1" 1))) (try (lambda () (string->number "1" 'a))))

;; literals read by the reader
(show '(1e2 #e1.5 #x10 -0.0 1/2 +i 1+0i 1.0+0.0i 1@0 |1e400| 1+ -))
(show (try (lambda () (read (open-input-string "1e400")))))
