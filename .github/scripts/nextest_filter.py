#!/usr/bin/env python3
"""Prints the nextest filterset CI's test run uses with `--run-ignored all`; with `--only
PREFIX`, the filterset of the ignored tests whose reason starts with PREFIX (the nightly
deep-learning workflow runs `--only weights:`).

Two kinds of test are `#[ignore]`d:

- slow ones, `#[ignore = "slow: ..."]`: too slow to wait for locally, but part of the suite.
  CI runs them.
- the rest: tools rather than tests (`fixture:`, `tool:`, `timing:`), and tests that need
  downloaded model weights (`weights:`, which the nightly deep-learning workflow runs). CI does
  not run them in the main suite. Every ignored test says why.

nextest cannot filter on why a test is ignored, so this reads the attributes from the sources
and excludes every ignored test that is not a slow one, by name.
"""

import pathlib
import re
import sys

IGNORE = re.compile(r'#\[ignore(?:\s*=\s*"([^"]*)")?\s*\]')
FN = re.compile(r'\bfn\s+(\w+)')


def ignored_tests(root):
    """Yields (name, reason) for every `#[ignore]`d fn under root."""
    for path in sorted(root.rglob("*.rs")):
        if "target" in path.parts:
            continue
        pending = None
        for line in path.read_text(encoding="utf-8").splitlines():
            m = IGNORE.search(line)
            if m:
                pending = m.group(1) or ""
                continue
            if pending is not None:
                f = FN.search(line)
                if f:
                    yield f.group(1), pending
                    pending = None


def main():
    args = sys.argv[1:]
    only = None
    if "--only" in args:
        i = args.index("--only")
        only = args[i + 1]
        del args[i:i + 2]
    root = pathlib.Path(args[0] if args else ".")
    reasons = list(ignored_tests(root))
    bare = sorted(n for n, r in reasons if not r)
    if bare:
        sys.exit(f"#[ignore] without a reason (write #[ignore = \"slow: ...\"], \"weights: ...\", ...): {', '.join(bare)}")
    if only is not None:
        names = sorted({n for n, r in reasons if r.startswith(only)})
        if not names:
            sys.exit(f"no ignored test's reason starts with {only!r}")
        print(f"{only} {', '.join(names)}", file=sys.stderr)
        print("test(/(^|::)(" + "|".join(names) + ")$/)")
        return
    tests = [(n, r.startswith("slow:")) for n, r in reasons]
    slow = sorted(n for n, s in tests if s)
    skip = sorted({n for n, s in tests if not s})
    print(f"slow (run): {', '.join(slow) or 'none'}", file=sys.stderr)
    print(f"ignored (not run): {', '.join(skip) or 'none'}", file=sys.stderr)
    if not skip:
        print("all()")
    else:
        print("not test(/(^|::)(" + "|".join(skip) + ")$/)")


if __name__ == "__main__":
    main()
