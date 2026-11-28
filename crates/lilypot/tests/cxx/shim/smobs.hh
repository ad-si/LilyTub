// Stand-in for lily/include/smobs.hh: the classes under test are built
// without Guile, so being a smob means nothing here.
#ifndef SMOBS_HH
#define SMOBS_HH

#include "lily-proto.hh"
#include "real.hh"
#include "warn.hh"

#include <string>
#include <vector>

typedef void *SCM;

template <class T>
class Simple_smob
{
};

#define DECLARE_SCHEME_CALLBACK(NAME, ARGS)

#endif /* SMOBS_HH */
