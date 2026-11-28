// Drives upstream's Beaming_pattern through pseudo-random scenarios: beat
// structures, subdivision settings, measure offsets, and stem sequences
// with rests, dotted rhythms and nested tuplets.  See run.sh.
//
// Each line of the output is one scenario: the seed, then for every stem
// the beamlet counts to the left and to the right and the rhythmic
// importance; after a `|`, the same for the second part of a pattern that
// was split, preceded by its measure offset.
//
// The unit tests in crates/lilytub/src/layout/beaming_pattern.rs replay
// exactly these scenarios: any change here must be mirrored there.

#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <string>
#include <vector>

// The scenarios inspect the internal state of the class.
#define private public
#include "beaming-pattern.hh"
#undef private

#include "duration.hh"
#include "tuplet-description.hh"

// Messages go to stderr: the Rust tests cannot observe them.
void
programming_error (const std::string &s, const std::string &)
{
  fprintf (stderr, "programming error: %s\n", s.c_str ());
}

// A fatal error would end the Rust test run too; no scenario may cause one.
void
WarningAsErrorExitDeferrer::non_deferrable_error (const std::string &s, const std::string &)
{
  printf ("FATAL %s\n", s.c_str ());
  exit (3);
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

struct Tup
{
  Rational start;
  Rational stop;
  unsigned num;
  unsigned den;
  int parent;
};

struct Stem
{
  Rational start;
  int durlog;
  int dots;
  Rational factor;
  bool invisible;
  int tuplet;
};

static std::vector<Tup> tups;
static std::vector<Stem> stems;

static void
add_note (Rng &r, Rational &pos, int durlog, int dots, Rational factor, int tuplet)
{
  bool invisible = r.below (8) == 0;
  stems.push_back ({pos, durlog, dots, factor, invisible, tuplet});
  pos += Rational (Duration (durlog, dots, factor));
}

// Fills `units` units of 2^-unit_log (times `factor`) with notes and
// nested tuplets.
static void
gen_group (Rng &r, Rational &pos, int unit_log, int units, Rational factor, int tuplet, int depth)
{
  // The tuplets that take the time of two units: the number of notes, the
  // number of notes they replace, and how much shorter the notes are.
  static const int choices[6][3] = {{3, 2, 0}, {5, 4, 1}, {6, 4, 1}, {7, 4, 1}, {3, 2, 0}, {9, 8, 2}};

  int remaining = units;
  while (remaining > 0)
    {
      uint32_t k = r.below (12);
      if (k == 0 && depth < 2 && remaining >= 2)
        {
          uint32_t c = r.below (6);
          int den = choices[c][0];
          int num = choices[c][1];
          int sub_log = unit_log + choices[c][2];
          Rational len = Rational (2) / Rational (1 << unit_log) * factor;
          int t = static_cast<int> (tups.size ());
          tups.push_back ({pos, pos + len, static_cast<unsigned> (num), static_cast<unsigned> (den), tuplet});
          gen_group (r, pos, sub_log, den, factor * Rational (num, den), t, depth + 1);
          remaining -= 2;
        }
      else if (k == 1 && remaining >= 2 && unit_log >= 3)
        {
          add_note (r, pos, unit_log - 1, 0, factor, tuplet);
          remaining -= 2;
        }
      else if (k == 2 && remaining >= 3 && unit_log >= 3)
        {
          add_note (r, pos, unit_log - 1, 1, factor, tuplet);
          remaining -= 3;
        }
      else if (k == 3 && unit_log <= 5)
        {
          add_note (r, pos, unit_log + 1, 0, factor, tuplet);
          add_note (r, pos, unit_log + 1, 0, factor, tuplet);
          remaining -= 1;
        }
      else if (k == 4 && unit_log <= 4)
        {
          add_note (r, pos, unit_log + 1, 1, factor, tuplet);
          add_note (r, pos, unit_log + 2, 0, factor, tuplet);
          remaining -= 1;
        }
      else
        {
          add_note (r, pos, unit_log, 0, factor, tuplet);
          remaining -= 1;
        }
    }
}

static void
dump (Beaming_pattern const &p)
{
  for (vsize i = 0; i < p.infos_.size (); i++)
    {
      // The rhythmic importance is not set for a pattern that is too
      // short to be beamed.
      int importance = p.infos_.size () > 1 ? p.infos_[i].rhythmic_importance_ : 0;
      printf (" %u,%u,%d", p.beamlet_count (i, LEFT), p.beamlet_count (i, RIGHT), importance);
    }
}

static void
scenario (int seed)
{
  Rng r (static_cast<uint64_t> (seed));
  tups.clear ();
  stems.clear ();

  // The options.
  static const int bases[8][2] = {{1, 4}, {1, 8}, {1, 4}, {1, 2}, {1, 16}, {3, 8}, {1, 4}, {3, 16}};
  uint32_t b = r.below (8);
  Rational beat_base (bases[b][0], bases[b][1]);
  uint32_t nbeats = 1 + r.below (4);
  std::vector<unsigned> beats;
  unsigned total = 0;
  for (uint32_t i = 0; i < nbeats; i++)
    {
      beats.push_back (1 + r.below (4));
      total += beats.back ();
    }
  Rational period = beat_base * Rational (total);
  uint32_t pk = r.below (6);
  if (pk == 0)
    period = Rational (1);
  else if (pk == 1)
    period = Rational (3, 4);

  Beaming_options o;
  o.subdivide_beams_ = r.below (2) == 0;
  o.strict_beat_beaming_ = r.below (4) == 0;
  o.respect_incomplete_beams_ = r.below (3) == 0;
  o.beat_base_ = beat_base;
  o.period_ = period;
  static const int mins[6][2] = {{0, 1}, {1, 8}, {1, 16}, {1, 32}, {1, 64}, {0, 1}};
  uint32_t mn = r.below (6);
  o.minimum_subdivision_interval_ = Rational (mins[mn][0], mins[mn][1]);
  static const int maxs[8][2] = {{0, 0}, {1, 4}, {1, 8}, {1, 16}, {3, 8}, {3, 16}, {0, 0}, {1, 2}};
  uint32_t mx = r.below (8);
  o.maximum_subdivision_interval_ = maxs[mx][1] ? Rational (maxs[mx][0], maxs[mx][1]) : Rational::infinity ();

  std::vector<Scm_node> nodes (beats.size ());
  std::vector<Scm_node> values (beats.size ());
  for (size_t i = 0; i < beats.size (); i++)
    {
      values[i] = {beats[i], nullptr, nullptr};
      nodes[i] = {0, &values[i], i + 1 < beats.size () ? &nodes[i + 1] : nullptr};
    }
  o.beat_structure_ = &nodes[0];

  // The music.  A negative start is what grace notes have.
  Rational pos (0);
  if (r.below (8) == 0)
    pos = Rational (-static_cast<int> (1 + r.below (16)), 16);
  uint32_t ngroups = 1 + r.below (4);
  for (uint32_t g = 0; g < ngroups; g++)
    {
      int unit_log = 3 + static_cast<int> (r.below (3));
      if (r.below (3) == 0)
        {
          static const int choices[8][2] = {{3, 2}, {5, 4}, {6, 4}, {7, 4}, {3, 2}, {7, 8}, {2, 3}, {4, 3}};
          uint32_t c = r.below (8);
          int den = choices[c][0];
          int num = choices[c][1];
          Rational len = Rational (num) / Rational (1 << unit_log);
          int t = static_cast<int> (tups.size ());
          tups.push_back ({pos, pos + len, static_cast<unsigned> (num), static_cast<unsigned> (den), -1});
          gen_group (r, pos, unit_log, den, Rational (num, den), t, 1);
        }
      else
        {
          int units = 1 + static_cast<int> (r.below (8));
          gen_group (r, pos, unit_log, units, Rational (1), -1, 0);
        }
    }

  // A beam may start and end in the middle of a tuplet.
  if (stems.size () > 3 && r.below (3) == 0)
    {
      uint32_t a = r.below (static_cast<uint32_t> (stems.size ()) - 2);
      stems.erase (stems.begin (), stems.begin () + a);
    }
  if (stems.size () > 3 && r.below (3) == 0)
    {
      uint32_t z = r.below (static_cast<uint32_t> (stems.size ()) - 2);
      stems.erase (stems.end () - z, stems.end ());
    }

  Rational measure_offset (0);
  switch (r.below (4))
    {
    case 1:
      measure_offset = Rational (static_cast<int> (r.below (32)), 16);
      break;
    case 2:
      measure_offset = Rational (static_cast<int> (r.below (24)), 12);
      break;
    case 3:
      measure_offset = Rational (static_cast<int> (r.below (64)), 32);
      break;
    default:
      break;
    }

  std::vector<Tuplet_description> descriptions (tups.size ());
  for (size_t i = 0; i < tups.size (); i++)
    {
      descriptions[i].start_ = tups[i].start;
      descriptions[i].stop_ = tups[i].stop;
      descriptions[i].numerator_ = tups[i].num;
      descriptions[i].denominator_ = tups[i].den;
      descriptions[i].parent_ = tups[i].parent >= 0 ? &descriptions[tups[i].parent] : nullptr;
    }

  Beaming_pattern p (measure_offset);
  for (Stem const &s : stems)
    p.add_stem (s.start, s.invisible, Duration (s.durlog, s.dots, s.factor), s.tuplet >= 0 ? &descriptions[s.tuplet] : nullptr);

  std::unique_ptr<Beaming_pattern> q;
  if (stems.size () >= 3 && r.below (4) == 0)
    {
      vsize i = r.below (static_cast<uint32_t> (stems.size ()) - 1);
      q = p.split_pattern (i, period);
    }

  printf ("%d", seed);
  p.beamify (o);
  dump (p);
  if (q)
    {
      printf (" | %lld/%lld", static_cast<long long> (q->measure_offset_.num ()), static_cast<long long> (q->measure_offset_.den ()));
      q->beamify (o);
      dump (*q);
    }
  printf ("\n");
}

int
main ()
{
  for (int seed = 0; seed < 6000; seed++)
    scenario (seed);
  return 0;
}
