\version "2.26.0"
rfz = #(make-dynamic-script "rfz")
\score {
  {
    c'4\f\p d'4\<\> e'4\! f'4\rfz | g'4\<\f a'4\!\> b'4\!\mp c''4\fp |
    c'4\< d'4\< e'4\! f'4\! | g'4\> a'4\> b'4\< c''4\n | c'1\espressivo
  }
  \midi { }
}
