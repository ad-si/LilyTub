%% Interprets music in a global context without translators and prints
%% every stream event that passes the global dispatcher, together with
%% the context tree at the end of each time step.  This exercises the
%% iterators and the context machinery in isolation.

#(define (trace-value v)
  (cond ((ly:context? v) (format #f "<~a~a>" (ly:context-name v)
                                 (if (string-null? (ly:context-id v)) "" (string-append "=" (ly:context-id v)))))
        ((ly:stream-event? v) (format #f "<event ~a>" (car (ly:event-property v 'class))))
        ((ly:music? v) (format #f "<music ~a>" (ly:music-property v 'name)))
        ((ly:moment? v) (format #f "~a" v))
        ((procedure? v) "<procedure>")
        ((ly:input-location? v) "<location>")
        ((pair? v) (cons (trace-value (car v)) (trace-value (cdr v))))
        ((and (number? v) (inexact? v)) (/ (round (* v 1e6)) 1e6))
        (else v)))

#(define (trace-tree ctx)
  (cons (trace-value ctx) (map trace-tree (ly:context-children ctx))))

#(define (trace-event ev)
  (let* ((class (car (ly:event-property ev 'class)))
         (props (sort (filter (lambda (p) (not (memq (car p) '(origin music-cause class))))
                              (append (ly:prob-mutable-properties ev)
                                      (ly:prob-immutable-properties ev)))
                      (lambda (a b) (string<? (symbol->string (car a)) (symbol->string (car b)))))))
    (format #t "~a~{ ~s~}\n" class (map (lambda (p) (cons (car p) (trace-value (cdr p)))) props))))

%% Context properties to print after each time step, for every context
%% that defines them itself.
#(define trace-properties '())

#(define (trace-context-properties ctx)
  (for-each
   (lambda (sym)
     (let ((v (ly:context-property ctx sym #:default 'trace-unset #:search-ancestors? #f)))
       (if (not (eq? v 'trace-unset))
           (format #t "  ~a.~a = ~s\n" (trace-value ctx) sym (trace-value v)))))
   trace-properties)
  (for-each trace-context-properties (ly:context-children ctx)))

%% The event classes to listen to.  Iterators ask whether anybody
%% listens to the class of an articulation.
#(define trace-event-classes '(StreamEvent))

trace =
#(define-void-function (output-def music) (ly:output-def? ly:music?)
  (let* ((global (ly:make-global-context output-def))
         (dispatcher (ly:context-events-below global)))
    (apply ly:add-listener trace-event dispatcher trace-event-classes)
    (ly:add-listener (lambda (ev)
                       (format #t "  tree: ~s\n" (trace-tree global))
                       (trace-context-properties global))
                     (ly:context-event-source global) 'OneTimeStep)
    ;; Music in a score passes these functions first (scorify-music);
    ;; among other things they give `<< \\ >>' its voices and quotes
    ;; their events.
    (ly:interpret-music-expression
     (fold (lambda (f m) (f m)) music toplevel-music-functions)
     global)
    (format #t "final tree: ~s\n\n" (trace-tree global))))
