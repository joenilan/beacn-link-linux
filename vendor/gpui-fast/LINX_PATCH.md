# Experimental LinX patch to GPUI Fast 0.1.23

Base: official crates.io archive SHA256 `40c4466236cb0d02818afc625222bf6189ae9b4e8013c57c6df3cadaab304d39`. Original Apache-2.0 license and notices preserved.

Upstream GPUI Fast 0.1.23 already carries two memory bounds that earlier LinX
patches had added to 0.1.10: a maximum of 8192 cached inactive list-row layout
nodes (`LIST_ROW_NODE_LINGER_MAX` in `src/fast/layout.rs`) and a byte limit for
each generation of each path cache (`src/fast/path_cache.rs`). The older
`layout_budget.rs` / dynamic active-tree budget patch is therefore dropped in
favour of upstream's fixed cap.

## Path-cache payload budget and probe

LinX keeps a single payload budget over the three path caches upstream now has
(`BUILT`, `BINNED`, `MOVED`), each with two generations: a generation may hold
one sixth of the total budget (8 MiB by default), so all six generations stay
within 8 MiB of recorded key/curve/tile payload. A single oversized shape still
renders but is not cached. Hash-map buckets, `Rc`/`Arc`/allocator overhead and
geometry owned by scenes are outside this accounting. Tessellation, binning and
translation are unchanged.

The optional `linx-path-probe` Cargo feature adds per-thread diagnostic counters
exposed as `gpui_fast::path_cache_probe() -> [entries, bytes, hits, misses]` and
lets `LINX_PATH_CACHE_BYTES` override the budget (`8388608` is the tested
8 MiB setting; `0` restores the count-only policy). The feature is forwarded
only by LinX's opt-in `perf-harness` build when Fast is selected. Ordinary
builds use the fixed budget without environment overrides or probe counters.
The `fast-memory-review` application feature labels a separate ordinary DEV
candidate; it does not enable the synthetic benchmark harness.

LinX's private tests with the earlier 0.1.10 patch found little benefit at 100%
app volumes, and an 8 MiB budget reduced the recorded retained payload and
post-close RSS in a 64-app fixture. Those measurements are workload
observations for 0.1.10, not a claim about 0.1.23 or a GPU/power claim. Owner
review remains required before changing the release backend.
