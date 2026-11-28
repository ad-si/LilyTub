// Stand-in for lily/include/duration.hh: a duration without Scheme.
#ifndef DURATION_HH
#define DURATION_HH

#include "rational.hh"

#include <cstdlib>

class Duration
{
public:
  int durlog_ = 0;
  int dots_ = 0;
  Rational factor_ {1};

  Duration () = default;
  Duration (int durlog, int dots, Rational factor)
    : durlog_ (durlog),
      dots_ (dots),
      factor_ (factor)
  {
  }

  int duration_log () const { return durlog_; }

  // As in lily/duration.cc.
  explicit operator Rational () const
  {
    Rational mom (1 << std::abs (durlog_));

    if (durlog_ > 0)
      mom = Rational (1) / mom;

    Rational delta = mom;
    for (int i = 0; i < dots_; i++)
      {
        delta /= Rational (2);
        mom += delta;
      }

    return mom * factor_;
  }
};

#endif /* DURATION_HH */
