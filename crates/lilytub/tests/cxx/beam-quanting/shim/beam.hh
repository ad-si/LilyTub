// Stand-in for lily/include/beam.hh.
#ifndef BEAM_HH
#define BEAM_HH

#include "lily-guile.hh"
#include "stem-info.hh"

struct Beam_segment
{
  int vertical_count_;
  Interval horizontal_;
  Beam_segment () { vertical_count_ = 0; }
};

struct Beam
{
  // As in lily/beam.cc.
  static Real get_beam_thickness (Grob *me)
  {
    SCM thickness = get_property (me, "beam-thickness");
    return (scm_is_number (thickness) ? from_scm<double> (thickness) : 0) * Staff_symbol_referencer::staff_space (me);
  }
};

#endif /* BEAM_HH */
