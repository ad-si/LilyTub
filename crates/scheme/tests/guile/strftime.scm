;; strftime: Gnulib's nstrftime with macOS's strftime for the locale-dependent
;; conversions (the C or an English locale).
(define specs
  '("%-d. %-m. %Y" "%A, %d. %B %Y"
    "%_d|%0e|%-e|%5d|%-5d|%_5m|%010Y|%+Y|%+6Y|%-y|%3y"
    "%a|%A|%b|%h|%B|%^a|%^B|%#A|%#b|%#Z|%#p|%^p|%P|%#P"
    "%10A|%-10A|%010A|%_10B|%^10b"
    "%c|%x|%X|%r|%R|%T|%D|%F|%10F|%+12F|%3F|%^c|%20R"
    "%Ec|%Ex|%EX|%Od|%OH|%Oy|%EY|%Ey|%EC|%Ed|%Ob|%OB|%Eb|%^Ed|%-Od|%3Ec|%OC|%OG|%Og|%OV|%Oq|%OY|%-Om"
    "%C|%-C|%5C|%g|%G|%V|%U|%W|%u|%w|%j|%-j|%k|%l|%-l|%_H|%q|%+4C|%_6G"
    "%p|%I|%H|%M|%S|%-S|%n|%t|%5n|%%|%5%|%-%|%Q|%:x|%:z|%::z|%:::z|%::::z|%z|%Z|%10z|%-z|%e"
    "%N|%3N|%_12N|%-N|%s|é%dü|%"
    ;; Short: this nstrftime pads before a sign without checking the buffer.
    "%_10z" "%_15s" "%_+8Y" "x%5"))
(define (with f secs) (let ((v (gmtime secs))) (f v) v))
(define times
  (list (gmtime 0) (gmtime 1700000000) (gmtime -100000000000) (gmtime 253402300799)
        (gmtime 1609459200) (gmtime 1704067199) (gmtime 1780000000) (gmtime -59000000000)
        (with (lambda (v) (vector-set! v 9 -3661) (vector-set! v 10 "CET")) 1700000000)
        (with (lambda (v) (vector-set! v 9 7200) (vector-set! v 8 1)) 1700000000)
        (with (lambda (v) (vector-set! v 8 -1) (vector-set! v 10 #f)) 1700000000)
        (with (lambda (v) (vector-set! v 10 #f)) 1700000000)
        (with (lambda (v) (vector-set! v 9 0) (vector-set! v 10 "-00")) 1700000000)
        (with (lambda (v) (vector-set! v 2 0) (vector-set! v 4 -1) (vector-set! v 6 9)) 1700000000)
        (with (lambda (v) (vector-set! v 4 14) (vector-set! v 3 -3) (vector-set! v 2 30)) 1700000000)
        (with (lambda (v) (vector-set! v 2 -5) (vector-set! v 7 -3) (vector-set! v 3 -2)) 1700000000)))
(for-each
 (lambda (t)
   (write t)
   (newline)
   (for-each (lambda (s) (write (strftime s t)) (newline)) specs))
 times)
(write (strftime "" (gmtime 0)))
(newline)
