;;; POSIX regular expressions: (ice-9 regex).

(use-modules (ice-9 regex) (srfi srfi-13))

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; The key of the error an expression raises.
(define-syntax err
  (syntax-rules ()
    ((_ expr) (catch #t (lambda () expr) (lambda (key . args) key)))))

;; Match of an extended, basic or flagged pattern.
(define (m pattern string . rest) (apply string-match pattern string rest))
(define (bre pattern string) (regexp-exec (make-regexp pattern regexp/basic) string))
(define (rx pattern string . flags) (regexp-exec (apply make-regexp pattern flags) string))
(define uni "naïve λ")

;; ---- basics
(t regexp/basic regexp/extended regexp/icase regexp/newline regexp/notbol regexp/noteol)
(t (regexp? (make-regexp "abc")) (regexp? "abc") (regexp? #f) (regexp? (m "a" "a")))
(t (m "b+" "aabbbcc") (m "x" "aabbbcc") (m "" "abc") (m "" "") (m "abc" "abc") (m "abc" "ab"))
(t (m "(a+)(x)?(b+)" "zaabbbcc") (m "(a)|(b)" "b") (m "(a)|b" "b") (m "((a)|(b))+" "ab") (m "(a)*b" "b") (m "(x)*" "abc") (m "()" "a"))
(t (m "(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)" "abcdefghijk"))
(t (m "^b" "abc" 1) (m "b" "abc" 3) (m "$" "abc" 3) (m "b" "abcabc" 2) (m "^" "abc" 3) (m "a" "bab" 0))
(t (err (m "b" "abc" 4)) (err (m "b" "abc" -1)) (err (m "a" "bab" 1.5)) (err (m 'a "a")) (err (m "a" 'a)) (err (m "(" "a")))
(let ((r (make-regexp "b+")) (s "abbbc"))
  (t (regexp-exec r s) (regexp-exec r s 2) (regexp-exec r s 4) (regexp-exec r s 5) (regexp-exec r "xyz") (eq? s (match:string (regexp-exec r s))))
  (t (err (regexp-exec r s 6)) (err (regexp-exec "b+" s)) (err (regexp-exec r 'abc)) (err (regexp-exec r s 0 'x)) (err (make-regexp 'abc)) (err (make-regexp "abc" 'foo))))

;; ---- flags
(t (rx "B" "abc" regexp/icase) (rx "[a-z]+" "ABC" regexp/icase) (rx "é" "É" regexp/icase) (m "é" "É") (rx "abc" "x\nABC" regexp/icase regexp/newline) (rx "ABC" "abc" (logior regexp/icase regexp/extended)))
(t (rx "^b" "a\nb" regexp/newline) (m "^b" "a\nb") (m "a.b" "a\nb") (rx "a.b" "a\nb" regexp/newline) (rx "a[^x]b" "a\nb" regexp/newline) (m "a[^x]b" "a\nb") (rx "a$" "a\nb" regexp/newline) (m "a$" "a\nb") (m "." "\n"))
(t (rx "a" "a" regexp/basic regexp/extended) (rx "a+" "A+" regexp/basic regexp/icase) (rx "a+" "aa+" regexp/extended regexp/basic) (rx "a+" "aa+" regexp/extended))
(let ((bol (make-regexp "^b")) (eol (make-regexp "c$")) (nl-bol (make-regexp "^a" regexp/newline)) (nl-eol (make-regexp "a$" regexp/newline)))
  (t (regexp-exec bol "abc" 1) (regexp-exec bol "abc" 1 regexp/notbol) (regexp-exec bol "bc" 0 regexp/notbol) (regexp-exec bol "bc" 0 regexp/noteol))
  (t (regexp-exec eol "abc") (regexp-exec eol "abc" 0 regexp/noteol) (regexp-exec eol "abc" 0 regexp/notbol) (regexp-exec eol "abc" 1 (logior regexp/notbol regexp/noteol)))
  (t (regexp-exec nl-bol "b\na" 2 regexp/notbol) (regexp-exec nl-bol "b\na" 2) (regexp-exec nl-bol "ba\na" 1 regexp/notbol) (regexp-exec nl-bol "a\na" 0 regexp/notbol))
  (t (regexp-exec nl-eol "a\na" 0 regexp/noteol) (regexp-exec nl-eol "ba" 0 regexp/noteol) (regexp-exec nl-eol "ba\n" 0 regexp/noteol) (regexp-exec nl-eol "ba")))
(t (regexp-exec (make-regexp "b") "abc" 0 regexp/noteol) (regexp-exec (make-regexp "b") "abc" 1 regexp/notbol) (regexp-exec (make-regexp "x*$") "abxx" 0 regexp/noteol) (regexp-exec (make-regexp "(^|x)a") "xa" 1 regexp/notbol))
(t (regexp-exec (make-regexp "\\bb") "ab" 1) (regexp-exec (make-regexp "\\Bb") "ab" 1) (regexp-exec (make-regexp "\\<b") "ab" 1) (regexp-exec (make-regexp "\\bb") "ab" 1 regexp/notbol) (regexp-exec (make-regexp "^\\bb") "ab" 1) (regexp-exec (make-regexp "^\\bb") "ab" 1 regexp/notbol))

;; ---- extended syntax
(t (m "a{2}" "aaa") (m "a{2,}" "aaaa") (m "a{1,2}" "aaaa") (m "a{,2}" "aaaa") (m "a{0}b" "ab") (m "(ab){2}" "ababab") (m "a}" "a}") (m "[a-c]{2,3}" "xabcabc"))
(t (m "a**" "aaa") (m "a+*" "aaa") (m "a*?" "aaa") (m "a+?" "aaa") (m "a??" "aaa") (m "a?*b" "aab") (m "a{2}{2}" "aaaaa") (m "(a|b)*c" "abbac") (m "x*" "abc"))
(t (m "(|a)" "a") (m "a|" "b") (m "|a" "a") (m "a||b" "b") (m "a|b|c$" "xc") (m "(^a)" "a") (m "(a$)" "a") (m "a|^b" "b") (m "x*^b" "b") (m "a^b" "a^b") (m "a$b" "a$b"))
(t (m ")" ")") (m "a)" "a)") (m "]" "]") (m "a]b" "a]b") (m "<a>" "<a>") (m "a&b" "a&b") (m "a-b~c" "a-b~c") (m "#" "a#b") (m "a b" "a b") (m "\n" "a\nb") (m "a\tb" "a\tb") (m "a/b" "a/b") (m "\"" "a\"b"))
(t (err (m "a{" "a{")) (err (m "a{x" "a{x")) (err (m "a{1" "a{1")) (err (m "a{1,x}" "a")) (err (m "a{2,1}" "a")) (err (m "a{99999}" "a")) (err (m "{" "{")) (err (m "(" "(")) (err (m "(a" "a")) (err (m "[" "[")) (err (m "*" "*")) (err (m "+" "+")))
(t (err (m "a|*" "a")) (err (m "(*a)" "a")) (err (m "^*a" "a")) (err (m "$*a" "a")) (err (m "\\" "\\")) (err (m "a\\" "a")) (err (m "(?i)a" "A")) (err (m "(?:a)" "a")) (err (m "a(?=b)" "ab")) (err (m "\\p{L}" "a")))
;; alternatives that are plain strings: the longest one wins
(t (m "a|ab" "xab") (m "ab|a" "xab") (m "(a|ab)c" "abc") (m "x(foo|foobar|fo)" "xfoobar") (m "(|a|ab|abc)" "abcd") (m "in|int|integer" "integers") (m "(in|int|integer)s" "integers") (m "(one|two|three)+" "onetwothreefour"))
(t (m "(a|ab)(c|bcd)(d*)" "abcd") (m "(a|ab)(bcd)?" "abcd") (m "(a|ab)(c|cd)" "abcd") (m "(a|ab)(b|bc)?" "abc") (m "(a|ab)*" "abab") (m "(a|ab)+" "abab") (m "(a|ab)?" "abab") (m "(a|ab){2}" "abab") (m "(a|ab)*?" "ab"))
(t (m "((a|ab))" "abab") (m "(x|(a|ab))" "abab") (m "(x|(a|ab))y" "aby") (m "(a|ab)$" "ab") (m "(a|a-b)\\b" "a-b") (m "^(a|ab)" "ab") (m "(a|ab)|x" "ab") (m "x|(a|ab)" "ab") (list-matches "do|double|dou" "do double dou d"))

;; ---- backslash escapes
(t (m "\\." "a.b") (m "\\*" "a*b") (m "\\+" "+") (m "\\?" "?") (m "\\(" "(") (m "\\)" ")") (m "\\[" "[") (m "\\]" "]") (m "\\{" "{") (m "\\}" "}") (m "\\|" "|") (m "\\^" "^") (m "\\$" "$") (m "\\\\" "\\"))
(t (m "\\-" "-") (m "\\/" "/") (m "\\\"" "\"") (m "\\#" "#") (m "\\&" "&") (m "\\~" "~") (m "\\ " " ") (m "\\é" "é") (m "\\_" "_") (m "\\:" ":") (m "\\," ",") (m "\\=" "=") (m "\\!" "!") (m "\\%" "%") (m "\\@" "@"))
(t (m "\\n" "n\n") (m "\\t" "t\t") (m "\\a" "a") (m "\\e" "e") (m "\\d+" "abc123d") (m "\\A" "A") (m "\\z" "z") (m "\\x41" "A x41") (m "\\p" "p") (m "\\u" "u") (m "\\Q" "Q") (m "\\0" "0") (m "\\k" "k"))
(t (m "\\w+" "foo_bar1 baz") (m "\\W+" "foo_bar1 baz") (m "\\s+" "foo \t bar") (m "\\S+" " foo \t bar") (m "\\w+" "  ") (m "[\\w]+" "aw\\"))
(t (m "\\bbar" "foobar bar") (m "\\Bbar" "foobar bar") (m "\\<bar\\>" "foobar bar") (m "bar\\>" "barx bar") (m "\\<" "<") (m "\\`a" "ba a") (m "\\`b" "ba a") (m "a\\'" "ab a") (m "b\\'" "ab a"))
;; (back-references to groups are not covered: the interpreter rejects them)
(t (err (m "\\1" "1")) (err (m "(a)\\2" "aa")))

;; ---- bracket expressions
(t (m "[abc]+" "xabcabcx") (m "[^abc]+" "abcxyzabc") (m "[a-c]+" "xabcd-") (m "[a-]+" "xa-b") (m "[-a]+" "xa-b") (m "[a^]+" "x^a") (m "[^^]+" "^a^") (m "[%--]+" "%&,-.") (m "[+--]+" "+,-."))
(t (m "[]a]+" "]a]b") (m "[^]a]+" "]a]b") (m "[]]" "a]c") (m "[a\\]]+" "a\\]b") (m "[\\n]+" "n\\\n") (m "[[]+" "a[[") (m "[a[]+" "a[[") (m "[[a]+" "a[[") (m "[.]" "a.b") (m "[*+?]+" "a*+?b") (m "[$^]+" "a$^b") (m "[(|)]+" "(|)"))
(t (m "[&&]+" "a&&") (m "[a&&b]+" "a&&b") (m "[a~~b]+" "~a~b") (m "[a-c&&b]+" "ab&c") (m "[:alpha:]+" "x:alpha:") (m "[a-cx-z]+" "abcxyzd") (m "[0-9a-fA-F]+" "xdeadBEEF9g") (m "[\"']+" "a\"'b") (m "[ \t\n]+" "a \t\nb"))
(t (m "[[:alpha:]]+" "12abC3") (m "[[:digit:]]+" "ab123c") (m "[[:digit:][:upper:]]+" "ab12ABc") (m "[^[:alpha:]]+" "ab12ABc") (m "[[:alnum:]_]+" "--ab_12--") (m "[[:upper:]]+" "abCDef") (m "[[:lower:]]+" "ABcdEF"))
(t (m "[[:space:]]+" "a \t\nb") (m "[[:blank:]]+" "a \t\nb") (m "[[:punct:]]+" "a.,;!b") (m "[[:xdigit:]]+" "xyzdeadBEEF9g") (m "[[:cntrl:]]+" "a\a\tb") (m "[[:graph:]]+" " ab! c") (m "[[:print:]]+" "\tab! c\n"))
(t (m "[[=a=]]+" "baab") (m "[[.a.]]+" "baab") (m "[[.-.]]+" "ba-ab") (m "[[.a.]-c]+" "xabcd") (m "[a-[.c.]]+" "xabcd") (m "[[:alpha:]-]+" "1ab-c2") (m "[^[:space:][:punct:]]+" "  ab1, c"))
(t (err (m "[[:foo:]]+" "foo")) (err (m "[[:alpha:]" "a")) (err (m "[[.hyphen.]]+" "-")) (err (m "[a-c-e]+" "a")) (err (m "[z-a]+" "a")) (err (m "[a--b]+" "a")) (err (m "[a" "a")) (err (m "[]" "a")) (err (m "[^]" "a")) (err (m "[^" "a")))

;; ---- basic syntax
(t (bre "a\\(b\\)\\{2\\}" "xabbb") (bre "a(b){2}" "a(b){2}") (bre "ab\\+" "abbb") (bre "ab+" "ab+") (bre "a\\|b" "b") (bre "a|b" "a|b") (bre "ab\\?c" "ac") (bre "ab?c" "ab?c"))
(t (bre "*a" "*a") (bre "\\(*a\\)" "*a") (bre "a\\|*b" "*b") (bre "^*a" "*a") (bre "a*" "aaa") (bre "a^b$c" "a^b$c") (bre "^a$" "a") (bre "\\(^a\\)" "a") (bre "a\\|^b" "b") (bre "\\(a$\\)" "a") (bre "a$\\|b" "a"))
(t (bre "\\(\\)" "aa") (bre "[a-c]\\+x\\.y." "abx.yz") (bre "\\(a\\|b\\)*c" "abac") (bre "a\\{2,3\\}" "aaaa") (bre "a\\{,2\\}" "aaaa") (bre "\\w\\+" "ab cd") (bre "[[:digit:]]\\{2\\}" "a123") (bre "a{2}" "aa{2}"))
(t (err (bre "a\\{2" "aa")) (err (bre "a\\{1,2\\}\\{2\\}" "aaaaa")) (err (bre "a**" "aa")) (err (bre "a\\)" "a)")) (err (bre "\\(a" "a")))

;; ---- non-ASCII text: offsets count characters
(t (m "ï(.)" uni) (m "[[:alpha:]]+" uni) (m "λ" uni) (m "λ$" uni 3) (m "e" uni 5) (m "a.c" "aλc") (m "λ+" "aλλc") (m "[λμ]+" "aλμc") (m "[^a]" "λ") (m "[α-ω]+" "abc λμν xyz") (m "\\w+" "λx. y"))
(let ((match (m "ï(v)(x)?" uni 1)))
  (t match (match:substring match) (match:substring match 1) (match:substring match 2) (match:start match) (match:end match) (match:start match 1) (match:prefix match) (match:suffix match)))
(t (map match:substring (list-matches "[^ ]+" "äb çd éf")) (map match:start (list-matches "λ" "aλbλ")) (regexp-substitute/global #f "λ" "aλbλ" 'pre "L" 'post) (regexp-substitute/global #f "[aeiou]" uni 'pre "é" 'post))

;; ---- match structures
(let ((match (m "(b+)(x)?" "aabbbcc")))
  (t match (vector? match) (regexp-match? match) (match:count match) (match:string match))
  (t (match:substring match) (match:substring match 0) (match:substring match 1) (match:substring match 2) (err (match:substring match 3)) (err (match:substring match -2)))
  (t (match:start match) (match:start match 1) (match:start match 2) (match:end match) (match:end match 1) (match:end match 2) (err (match:start match 3)) (err (match:end match 5)))
  (t (match:prefix match) (match:suffix match) (vector-ref match 0) (vector-ref match 1) (vector-ref match 3) (vector-length match)))
(t (regexp-match? #f) (regexp-match? "abc") (regexp-match? (vector "a" (cons 1 2))) (regexp-match? (vector "a" 1)) (regexp-match? (vector 'a (cons 1 2))) (regexp-match? (vector "a")) (err (regexp-match? (vector))))
(t (match:substring (vector "hello" (cons 1 3))) (match:prefix (vector "hello" (cons 1 3))) (match:suffix (vector "hello" (cons 1 3))) (match:count (vector "hello" (cons 1 3))))
(t (err (match:substring #f)) (err (match:start "abc")) (err (match:prefix #f)) (err (match:count #f)) (err (match:string 5)))
(let ((s "abc")) (t (eq? s (match:string (m "b" s))) (eq? s (match:string (car (list-matches "b" s))))))

;; ---- regexp-quote
(t (regexp-quote "a.b*c+d?e(f)g[h]i{j}k|l^m$n\\o λ") (regexp-quote "") (regexp-quote "plain") (err (regexp-quote 'a)))
(define specials "a.b*c+d?e(f)g[h]i{j}k|l^m$n\\o λ")
(t (m (regexp-quote specials) (string-append "xx" specials "yy")) (bre (regexp-quote specials) (string-append "xx" specials "yy")) (m (regexp-quote "1+1=2?") "is 1+1=2? yes"))

;; ---- regexp-substitute
(let ((match (m "(b+)(x)?" "aabbbcc")))
  (t (regexp-substitute #f match 'pre "<" 1 ">" 'post) (regexp-substitute #f match 0 2 0) (regexp-substitute #f match) (regexp-substitute #f match "only") (regexp-substitute #f match 'post 'pre))
  (t (err (regexp-substitute #f match 'foo)) (err (regexp-substitute #f match 5)) (err (regexp-substitute #f match 1.5)) (err (regexp-substitute #f #f 'pre)))
  (t (call-with-output-string (lambda (port) (t (regexp-substitute port match 'pre "X" 'post)))))
  (regexp-substitute (current-output-port) match 'pre "[" 0 "]" 'post)
  (newline))

;; ---- regexp-substitute/global
(define (sub pattern string . items) (apply regexp-substitute/global #f pattern string items))
(t (sub "b" "abcabc" 'pre "X" 'post) (sub "b" "abcabc" 'pre "X") (sub "b" "abcabc" "X" 'post) (sub "b" "abcabc" 'post 'pre "X") (sub "b" "abcabc" 'pre "X" 'post 'post) (sub "b" "abcabc" 'pre "X" 'post "!"))
(t (sub "zzz" "abcabc" 'pre "X" 'post) (sub "zzz" "abcabc" 'pre "X") (sub "b" "abcabc") (sub "b" "" 'pre "X" 'post) (sub "b" "bbb" 'pre 'post) (sub "b+" "abbbcb" 'pre "<" 0 ">" 'post))
(t (sub "(b)(x)?" "abcabc" 'pre 1 2 0 'post) (sub "(a)(b)?" "abca" 'pre "[" 2 1 "]" 'post) (err (sub "b" "abc" 'pre 3 'post)))
(t (sub "b" "abcabc" 'pre (lambda (match) (string-upcase (match:substring match))) 'post) (sub "b" "abcabc" 'pre (lambda (match) 42) 'post) (sub "[a-z]+" "foo bar" 'pre (lambda (match) (string-reverse (match:substring match))) 'post))
(t (sub "[0-9]+" "a1b22c333" 'pre (lambda (match) (number->string (* 2 (string->number (match:substring match))))) 'post) (sub "b" "abcabc" 'pre (lambda (match) (list (match:start match) (match:end match))) 'post))
(t (err (sub "b" "abcabc" 'pre 'foo 'post)) (err (sub "b" "abcabc" 'pre 1.5 'post)) (err (sub "(" "abc" 'pre 'post)) (err (sub 5 "abc" 'pre 'post)) (err (sub "b" 'abc 'pre 'post)))
(t (sub (make-regexp "B" regexp/icase) "abcabc" 'pre "X" 'post) (sub "" "abc" 'pre "-" 'post) (sub "x*" "abc" 'pre "-" 'post) (sub "b*" "abbc" 'pre "-" 'post) (sub "^a" "aaa" 'pre "X" 'post) (sub "a$" "aaa" 'pre "X" 'post) (sub "^" "abc" 'pre ">" 'post) (sub "$" "abc" 'pre "<" 'post))
(t (sub "[ \t\n]+" "  hello   big\tworld \n" 'pre " " 'post) (sub "\\bb" "ab b bb" 'pre "X" 'post) (sub "\\<a" "aaa a" 'pre "X" 'post) (sub "\\Ba" "aaa a" 'pre "X" 'post) (sub "a\\>" "aa a" 'pre "X" 'post) (sub "^\\w" "ab cd" 'pre "X" 'post))
(t (sub (make-regexp "^a" regexp/newline) "aa\naa\n\na" 'pre "X" 'post) (sub (make-regexp "^" regexp/newline) "aa\naa\n\na" 'pre "X" 'post) (sub (make-regexp "$" regexp/newline) "aa\naa\n\na" 'pre "X" 'post) (sub (make-regexp "^$" regexp/newline) "aa\n\n\na\n" 'pre "X" 'post))
(t (sub "\\\\" "a\\b\\c" 'pre "/" 'post) (sub "\\." "a.b.c" 'pre "" 'post) (sub "[<>&]" "<a & b>" 'pre (lambda (match) (string-append "&#" (number->string (char->integer (string-ref (match:substring match) 0))) ";")) 'post))
(t (call-with-output-string (lambda (port) (t (regexp-substitute/global port "b" "abcabc" 'pre "X" 'post)))))
(regexp-substitute/global (current-output-port) "[aeiou]" "hello world" 'pre "*" 'post)
(newline)
(t (string-length (sub "a" (make-string 3000 #\a) 'pre "bb" 'post)) (string-length (sub "a" (make-string 3000 #\a) 'pre "b" 'post "c")))

;; ---- list-matches and fold-matches
(t (list-matches "[a-z]+" "abc 42 def 78") (list-matches "" "abc") (list-matches "x*" "axxb") (list-matches "^a" "aaa") (list-matches "a" "AaA" regexp/notbol) (list-matches "z" "abc") (list-matches "b" ""))
(t (map match:substring (list-matches (make-regexp "^a." regexp/newline) "ab\nac\nad")) (map match:substring (list-matches "(a)(b)?" "ab a ab")) (map (lambda (match) (match:substring match 2)) (list-matches "(a)(b)?" "ab a ab")))
(t (map match:substring (list-matches (make-regexp "[a-z]+" regexp/icase) "Hello World 42")) (map match:start (list-matches "a$" "aa" regexp/noteol)) (map match:start (list-matches "a" "aaa" regexp/noteol)))
(t (fold-matches "[a-z][0-9]" "abc x1 def a5" 0 (lambda (match count) (+ count 1))) (fold-matches "[a-z][0-9]" "abc x1 def a5" '() (lambda (match acc) (cons (match:substring match) acc))))
(t (fold-matches "a" "aaa" '() (lambda (match acc) (cons (match:start match) acc)) regexp/notbol) (fold-matches (make-regexp "a") "bab" 'init (lambda (match acc) (match:prefix match))) (fold-matches "z" "abc" 'init (lambda (match acc) 'changed)))
(t (err (list-matches "(" "abc")) (err (list-matches "a" 'abc)) (err (fold-matches "a" "abc" 0 (lambda (match acc) (car acc)))) (err (list-matches 5 "abc")))

;; ---- patterns in the style of LilyPond's Scheme code
(t (m "^[a-zA-Z]+$" "Staff") (m "^[a-zA-Z]+$" "Staff1") (m "\\.ly$" "score.ly") (m "^(.*)\\.([^.]*)$" "path/to/file.tar.gz") (m "([0-9]+)\\.([0-9]+)\\.([0-9]+)" "version 2.24.3 stable"))
(t (map match:substring (list-matches "[^ \t\n]+" "  several   words\there\n")) (sub "-+" "a--b---c-d" 'pre "-" 'post) (sub "[^a-zA-Z0-9]" "Hello, World! 42" 'pre "_" 'post) (sub "([a-z])([A-Z])" "camelCaseName" 'pre 1 "-" 2 'post))
(t (m "^([^:]*):([^:]*):(.*)$" "one:two:three:four") (m "[[:space:]]*=[[:space:]]*" "key  =  value") (m "^#!" "#!/bin/sh") (m "(^| )([0-9]+)( |$)" "a 12 b") (m "\\\\([a-zA-Z]+)" "text \\markup { }"))
