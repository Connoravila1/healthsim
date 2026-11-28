# Automatic calibration fit

`healthsim-cli fit` tunes numbers; people fix mechanisms. It searches the sourced `[low, high]` range of the free
parameters for settings that bring the model inside the calibration targets, by history matching in waves: wave 1 is
a Latin hypercube over the whole ranges, later waves sample inside the bounding box of the points that no matchable
target finds implausible (a quarter of each wave still explores the whole ranges). Every point is scored per target by
implausibility, `|model - target| / sqrt(sd_target^2 + var_model)`, where `sd_target` is half the widest half-width of the
target's pass band (so the band edge sits at 2) and `var_model` the variance of the mean over runs (a 2% relative
stand-in with a single run). A target passes by the same rule as `calibrate`. Targets that no evaluated point ever gets
within the cutoff of are left out of the region test and listed in the summary: they say a mechanism is wrong, not a
number. Every evaluation uses the same run seeds (common random numbers), so differences come from the parameters.
Values never leave `[low, high]`.

## Build and run on the spare laptop

```sh
ssh spare
cd ~/healthsim            # a checkout of the repository
CARGO_BUILD_JOBS=2 cargo build --release -p hs-cli
mkdir -p /data/healthsim/fit1
nohup target/release/healthsim-cli fit \
    --out /data/healthsim/fit1 --people 10000 --runs 2 --budget 1500 --waves 10 \
    --confirm-top 16 --confirm-people 30000 --confirm-runs 2 --threads 8 --max-free 40 \
    > /data/healthsim/fit1/fit.log 2>&1 &
tail -f /data/healthsim/fit1/fit.log
```

To continue after a kill or reboot, run the same command with `--resume` added (the settings must be identical; the
fit refuses otherwise, and refuses to overwrite an existing `--out` without `--resume`). Finished evaluations are on disk
in `evals.jsonl` the moment they end; an interrupted wave redoes only the missing points. `--free FILE` names the
parameters to vary (one key per line, `#` comments); without it every Assumption-graded or tunable parameter under
`coverage.` and `market.` with a range is used (`--free-prefix` changes the domains, `--max-free N` keeps a seeded random
subset). Name the parameters behind failing targets in a file when you can: the search is far stronger in 30 dimensions
than in 300.

That configuration is sized from measured times on one core: a 10,000 x 1 evaluation takes about 50 seconds and a
30,000 x 2 one about 3.3 minutes per run (both with another build running on the machine). 1,500 screening evaluations of
10,000 x 2 cost about 43 core-hours and the 16 confirmations about 2 core-hours, so on 8 cores (four evaluations at a
time, two threads each) the run takes roughly 6 hours, leaving margin inside a night. Use `--runs 1` to double the
number of points at the price of a cruder noise estimate. Keep `--max-free` near 40: more dimensions need many more points.

## Reading the results

Open `summary.md` in the output directory (rewritten after every wave). It gives the best point (most targets passed,
at confirmation fidelity if `--confirm-top` ran), the fitted values against the defaults and their position in the
range, the waves, and above all the table "Targets no evaluated point reached": for each target no screening point came
within the cutoff of, the closest value seen, the whole range the model took, and the gap. A wide range that still misses
the band means no setting inside the sourced ranges can hit it; look for a missing or wrong mechanism, or a range that
is wrongly narrow. `evals.jsonl` has one line per evaluation (parameters, per-target model value, implausibility, pass).
To check the best point, run `healthsim-cli calibrate --params /data/healthsim/fit1/best/params --people 30000 --runs 2`;
`best/params/` is a full copy of `params/` in which each fitted `value` line carries a comment naming the fit and the
default it replaced, and `best/fit_overlay.toml` lists the same values with their ranges. Copy values back into the real
`params/` by hand, raising the evidence grade only if the fit is backed by data rather than by the targets themselves.
