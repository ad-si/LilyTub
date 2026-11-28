\version "2.26.0"

%% Oracle for Grob::get_print_stencil, which only System::get_paper_system
%% calls: every case of print-stencil-cases.scm is engraved as a score
%% with one note head carrying the properties of the case, and the note
%% head's part of the system stencil is printed.
%%
%% Record with ./record.sh; the unit tests of crates/lilytub/src/grob
%% compare LilyTub's get_print_stencil with the recorded output.

%% record.sh runs LilyPond in this directory.
#(load (string-append (getcwd) "/print-stencil-cases.scm"))

#(define (mentions-note-head? expr)
   (cond ((ly:grob? expr) (eq? (grob::name expr) 'NoteHead))
         ((pair? expr) (or (mentions-note-head? (car expr)) (mentions-note-head? (cdr expr))))
         (else #f)))

#(define (case-score properties)
   (let* ((overrides (map (lambda (entry)
                            (make-music 'OverrideProperty 'symbol 'NoteHead 'grob-property-path (list (car entry))
                                        'grob-value (cdr entry) 'pop-first #t))
                          (cons (cons 'stencil print-stencil-base) properties)))
          (note (make-music 'NoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch 0 0))))
     (ly:make-score (make-music 'ContextSpeccedMusic 'context-type 'Voice 'create-new #t
                                'element (make-music 'SequentialMusic 'elements (append overrides (list note)))))))

%% The stencil of a system is (combine-stencil (translate-stencil offset expr) ...).
#(define (note-head-expression system)
   (let ((found (filter mentions-note-head? (cdr (ly:stencil-expr (ly:prob-property system 'stencil))))))
     (if (pair? found) (caddr (car found)) 'not-printed)))

\paper {
  %% One system per score, in the order of the cases.
  #(define (page-post-process layout pages)
     (let ((systems (filter (lambda (line) (ly:grob? (ly:prob-property line 'system-grob)))
                            (apply append (map (lambda (page) (ly:prob-property page 'lines)) pages)))))
       (for-each (lambda (entry system)
                   (write (car entry))
                   (display ": ")
                   (write (print-stencil-rounded (note-head-expression system)))
                   (newline))
                 print-stencil-cases systems)))
}

#(for-each (lambda (entry) (add-score (case-score (cdr entry)))) print-stencil-cases)
