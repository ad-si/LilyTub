// Stand-in for lily/include/tuplet-description.hh: what Beaming_pattern
// uses of a tuplet, with the start and the stop given directly.
#ifndef TUPLET_DESCRIPTION_HH
#define TUPLET_DESCRIPTION_HH

#include "lily-guile.hh"
#include "rational.hh"

struct Tuplet_description
{
  Rational start_;
  Rational stop_;

  Tuplet_description *parent_ = nullptr;

  unsigned numerator_ = 0;
  unsigned denominator_ = 0;

  Rational const &tuplet_start () const { return start_; }
  Rational const &tuplet_stop () const { return stop_; }
  SCM self_scm () const { return nullptr; }
};

#endif // TUPLET_DESCRIPTION_HH
