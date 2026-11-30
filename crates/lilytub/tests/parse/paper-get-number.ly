% ly:paper-get-number is from_scm<double>: an error for variables that are
% unset or not real numbers.
\version "2.26.0"

#(define (show x) (write x) (newline))
#(define (try def sym)
  (catch #t
    (lambda () (ly:paper-get-number def sym))
    (lambda (key . args) (list key args))))

#(show (try $defaultpaper 'paper-width))
#(show (try $defaultpaper 'indent))
#(show (try $defaultpaper 'line-width))
#(show (try $defaultpaper 'no-such-variable))
#(ly:output-def-set-variable! $defaultpaper 'test-string "abc")
#(ly:output-def-set-variable! $defaultpaper 'test-rational 3/4)
#(ly:output-def-set-variable! $defaultpaper 'test-integer 7)
#(show (try $defaultpaper 'test-string))
#(show (try $defaultpaper 'test-rational))
#(show (try $defaultpaper 'test-integer))
#(show (try $defaultlayout 'line-width))
