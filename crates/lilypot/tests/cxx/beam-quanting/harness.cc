// Drives the calculations of upstream's Beam_scoring_problem through
// pseudo-random scenarios: beams with up to eight stems (normal, kneed,
// cross-staff, with invisible stems and chords), collisions, and the
// properties that steer the calculation.  See run.sh.
//
// Three lines are printed per scenario, each starting with the seed:
//
//   slope   the unquanted positions and the musical dy after
//           least_squares_positions () and slope_damping ()
//   shift   the unquanted positions after shift_region_to_valid ()
//   solve   the result of solve (), and the score card of the winning
//           configuration with the number of configurations that were
//           scored completely (the `annotation' property), or `-'
//
// The unit tests in crates/lilypot/src/layout/beam_quanting.rs replay
// exactly these scenarios: any change here must be mirrored there.
//
// Numbers are printed as the bit pattern of the double, so that the
// comparison is exact; NaN is printed as "nan" whatever its sign.

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

// The scenarios set the internal state of the class.
#define private public
#include "beam-scoring-problem.hh"
#undef private

// Messages go to stderr: the Rust tests cannot observe them.
void
programming_error (const std::string &s, const std::string &)
{
  fprintf (stderr, "programming error: %s\n", s.c_str ());
}

std::string
_ (char const *ch)
{
  return ch;
}

// As in lily/stem.cc.
Stem_info::Stem_info ()
{
  ideal_y_ = shortest_y_ = 0;
  dir_ = CENTER;
}

void
Stem_info::scale (Real x)
{
  ideal_y_ *= x;
  shortest_y_ *= x;
}

// The real constructor collects the data from the grobs; here the
// scenario fills it in.
Beam_scoring_problem::Beam_scoring_problem (Grob *me, Drul_array<Real> ys, bool align_broken_intos)
{
  beam_ = static_cast<Spanner *> (me);
  unquanted_y_ = ys;
  align_broken_intos_ = align_broken_intos;
}

struct Rng
{
  uint64_t s;

  explicit Rng (uint64_t seed)
    : s (seed * 0x9E3779B97F4A7C15ULL + 1)
  {
  }

  uint32_t next ()
  {
    s = s * 6364136223846793005ULL + 1442695040888963407ULL;
    return static_cast<uint32_t> (s >> 33);
  }

  // An integer from 0 up to n - 1.
  uint32_t below (uint32_t n) { return next () % n; }
};

static void
num (double x)
{
  if (std::isnan (x))
    {
      printf (" nan");
      return;
    }
  uint64_t bits;
  memcpy (&bits, &x, sizeof bits);
  printf (" %016llx", static_cast<unsigned long long> (bits));
}

static void
scenario (int seed)
{
  Rng r (static_cast<uint64_t> (seed));

  Output_def layout;
  layout.variables_["line-thickness"] = make_number (0.1);
  layout.variables_["debug-beam-scoring"] = make_boolean (true);
  Spanner beam;
  beam.layout_ = &layout;
  Beam_scoring_problem p (&beam, Drul_array<Real> (infinity_f, -infinity_f), false);

  // The beam.
  double length_fraction = r.below (4) == 0 ? 0.8 : 1.0;
  static const double thicknesses[4] = {0.48, 0.48, 0.384, 0.3};
  double prop_thickness = thicknesses[r.below (4)];
  beam.properties_["beam-thickness"] = make_number (prop_thickness);
  p.staff_space_ = r.below (4) == 0 ? 0.875 : 1.0;
  p.beam_thickness_ = prop_thickness / p.staff_space_;
  p.line_thickness_ = 0.1 / p.staff_space_;
  p.length_fraction_ = length_fraction;
  uint32_t count_a = r.below (6);
  uint32_t count_b = r.below (6);
  p.max_beam_count_ = 1 + static_cast<int> (count_a < count_b ? count_a : count_b);
  double translation = p.max_beam_count_ < 4 ? (2 * 1.0 * length_fraction + 0.1 * length_fraction - prop_thickness) / 2.0
                                             : (3 * 1.0 * length_fraction + 0.1 * length_fraction - prop_thickness) / 3.0;
  p.beam_translation_ = translation / p.staff_space_;
  p.musical_dy_ = 0;
  p.do_initial_slope_calculations_ = true;

  // The defaults of Beam_quant_parameters::fill ().
  p.parameters_.BEAM_EPS = 1e-3;
  p.parameters_.REGION_SIZE = 2;
  p.parameters_.SECONDARY_BEAM_DEMERIT = 10.0 * exp (-8 * fabs (1.0 - length_fraction));
  p.parameters_.STEM_LENGTH_DEMERIT_FACTOR = 5;
  p.parameters_.HORIZONTAL_INTER_QUANT_PENALTY = 500;
  p.parameters_.STEM_LENGTH_LIMIT_PENALTY = 5000;
  p.parameters_.DAMPING_DIRECTION_PENALTY = 800;
  p.parameters_.HINT_DIRECTION_PENALTY = 20;
  p.parameters_.MUSICAL_DIRECTION_FACTOR = 400;
  p.parameters_.IDEAL_SLOPE_FACTOR = 10;
  p.parameters_.ROUND_TO_ZERO_SLOPE = 0.02;
  p.parameters_.COLLISION_PENALTY = 500;
  p.parameters_.COLLISION_PADDING = 0.5 * (length_fraction * length_fraction);
  p.parameters_.STEM_COLLISION_FACTOR = 0.1;

  // The stems.
  uint32_t n = 1 + r.below (8);
  bool knee = r.below (6) == 0;
  Direction main_dir = r.below (2) ? UP : DOWN;
  beam.properties_["direction"] = make_number (main_dir);
  double x = r.below (200) / 100.0;
  int pos = static_cast<int> (r.below (13)) - 6;
  bool cross = r.below (10) == 0;
  Drul_array<bool> dirs_found;
  p.normal_stem_count_ = 0;
  for (uint32_t i = 0; i < n; i++)
    {
      Direction d = main_dir;
      if (knee && r.below (2) == 0)
        d = -main_dir;
      pos += static_cast<int> (r.below (7)) - 3;
      int span = 0;
      if (r.below (4) == 0)
        span = 2 * (1 + static_cast<int> (r.below (2)));
      Interval heads (pos, pos + span);
      bool normal = r.below (10) != 0;
      double head_y = heads[d] * 0.5;
      Stem_info si;
      si.dir_ = d;
      double ideal_length = 3.0 + r.below (100) / 100.0;
      double shortest_length = 2.0 + r.below (50) / 100.0;
      si.ideal_y_ = head_y + d * ideal_length;
      si.shortest_y_ = head_y + d * shortest_length;
      p.stem_infos_.push_back (si);
      p.chord_start_y_.push_back (heads[-d] * 0.5);
      p.head_positions_.push_back (heads);
      p.beam_multiplicity_.push_back (Slice (0, static_cast<int> (r.below (3))));
      p.is_normal_.push_back (normal);
      double ypos = 0.0;
      if (cross && r.below (2) == 0)
        ypos = (static_cast<int> (r.below (17)) - 8) * 0.5;
      p.stem_ypositions_.push_back (ypos);
      p.base_lengths_.push_back (-ypos);
      p.stem_xpositions_.push_back (x);
      dirs_found[d] = true;
      if (normal)
        p.normal_stem_count_++;
      x += 1.0 + r.below (300) / 100.0;
    }
  if (n > 1)
    p.x_span_ = p.stem_xpositions_.back () + r.below (3) * 0.5;
  else
    p.x_span_ = r.below (2) * 1.5;

  p.is_knee_ = dirs_found[DOWN] && dirs_found[UP];
  p.is_xstaff_ = cross;
  static const double radii[4] = {2.0, 2.0, 2.0, 1.0};
  p.staff_radius_ = radii[r.below (4)];
  int count_left = 1 + static_cast<int> (r.below (static_cast<uint32_t> (p.max_beam_count_)));
  int count_right = 1 + static_cast<int> (r.below (static_cast<uint32_t> (p.max_beam_count_)));
  p.edge_beam_counts_ = {count_left, count_right};
  p.edge_dirs_ = {};
  if (p.normal_stem_count_)
    p.edge_dirs_ = {p.stem_infos_[0].dir_, p.stem_infos_.back ().dir_};

  // As in init_instance_variables ().
  for (const auto d : {LEFT, RIGHT})
    {
      p.quant_range_[d].set_full ();
      int edge = -1;
      for (uint32_t i = 0; i < n; i++)
        if (p.is_normal_[i])
          {
            edge = static_cast<int> (i);
            if (d == LEFT)
              break;
          }
      if (edge < 0)
        continue;

      Real stem_offset = p.stem_ypositions_[edge];
      Interval heads = p.head_positions_[edge] * 0.5 * p.staff_space_;

      Direction ed = p.edge_dirs_[d];
      heads.widen (0.5 * p.staff_space_ + (p.edge_beam_counts_[d] - 1) * p.beam_translation_ + p.beam_thickness_ * .5);
      p.quant_range_[d][-ed] = heads[ed] + stem_offset;
    }

  // The collisions.
  uint32_t ncoll = 0;
  if (r.below (5) >= 3)
    ncoll = 1 + r.below (4);
  for (uint32_t c = 0; c < ncoll; c++)
    {
      Beam_collision col;
      col.x_ = -0.5 + r.below (1000) / 1000.0 * (p.x_span_ + 1.0);
      double y0 = (static_cast<int> (r.below (160)) - 80) / 10.0;
      double h = 0.5 + r.below (40) / 10.0;
      col.y_ = Interval (y0, y0 + h);
      uint32_t kind = r.below (6);
      if (kind == 0)
        col.y_[UP] = infinity_f;
      else if (kind == 1)
        col.y_[DOWN] = -infinity_f;
      col.base_penalty_ = 0.1 + r.below (20) / 10.0;
      col.beam_y_.set_empty ();
      uint32_t beams_there = r.below (4);
      for (uint32_t k = 0; k < beams_there; k++)
        col.beam_y_.add_point (static_cast<double> (k) * p.beam_translation_ * (main_dir == UP ? -1.0 : 1.0));
      col.beam_y_.widen (0.5 * p.beam_thickness_);
      p.collisions_.push_back (col);
    }

  // The properties.
  static const double dampings[8] = {1.25, 1.25, 1.25, 1.25, 0.0, 10000.0, 2.5, 1.25};
  beam.properties_["damping"] = make_number (dampings[r.below (8)]);
  uint32_t ck = r.below (8);
  if (ck == 0)
    beam.properties_["concaveness"] = make_number (0.0);
  else if (ck == 1)
    beam.properties_["concaveness"] = make_number (0.3);
  else if (ck == 2)
    beam.properties_["concaveness"] = make_number (10000.0);

  p.least_squares_positions ();
  p.slope_damping ();
  printf ("%d slope", seed);
  num (p.unquanted_y_[LEFT]);
  num (p.unquanted_y_[RIGHT]);
  num (p.musical_dy_);
  printf ("\n");

  p.shift_region_to_valid ();
  printf ("%d shift", seed);
  num (p.unquanted_y_[LEFT]);
  num (p.unquanted_y_[RIGHT]);
  printf ("\n");

  if (r.below (20) == 0)
    beam.properties_["skip-quanting"] = make_boolean (true);
  if (r.below (12) == 0)
    {
      double inspect_left = static_cast<int> (p.unquanted_y_[LEFT]) + (static_cast<int> (r.below (9)) - 4) * 0.25;
      double inspect_right = static_cast<int> (p.unquanted_y_[RIGHT]) + (static_cast<int> (r.below (9)) - 4) * 0.25;
      beam.properties_["inspect-quants"] = make_pair (inspect_left, inspect_right);
    }
  if (r.below (10) == 0)
    {
      p.align_broken_intos_ = true;
      double endpoint_left = r.below (5) / 10.0;
      double endpoint_right = 0.5 + r.below (6) / 10.0;
      beam.properties_["normalized-endpoints"] = make_pair (endpoint_left, endpoint_right);
    }

  Drul_array<Real> result = p.solve ();
  printf ("%d solve", seed);
  num (result[LEFT]);
  num (result[RIGHT]);
  SCM annotation = get_property (&beam, "annotation");
  printf (" %s\n", annotation ? annotation->string.c_str () : "-");
}

int
main ()
{
  for (int seed = 0; seed < 2500; seed++)
    scenario (seed);
  return 0;
}
