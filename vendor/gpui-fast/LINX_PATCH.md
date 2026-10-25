# Experimental LinX patch to GPUI Fast 0.1.10

Base: official crates.io archive SHA256 f539554aee0e994d84014d99e85f3923db613a62a94f248a6559e628bbb0b0be. Original Apache-2.0 license and notices preserved.

The inactive list-layout node budget from Jawjack is ported: src/fast/layout.rs, src/fast/mod.rs, and new src/fast/layout_budget.rs. No Jawjack-specific window, text, accessibility or control hooks are imported. Active nodes remain protected; unused nodes are bounded relative to the claimed tree, newer entries preferred, subject to the existing 240-frame age cap.

This is opt-in through the LinX gpui-fast feature; it is not enabled in normal releases. Evaluate LinX workloads independently before adoption.

## Tessellated path payload budget

Experimental Fast also carries Wavelane's two-generation path-cache payload
budget: each generation keeps at most 4 MiB of key/vector/Path payload, so the
two together keep at most 8 MiB. The existing 2048-entry ceiling remains.
Oversized shapes still render but are not cached. Tessellation and translation
are unchanged. Hash-map buckets, Rc/allocator overhead, and geometry owned by
scenes are outside this payload limit.

`linx-path-probe` adds current-thread counters and a diagnostic policy override
(`LINX_PATH_CACHE_BYTES=0` restores the original count-only policy). It is
forwarded only by LinX's opt-in `perf-harness` when Fast is selected. Ordinary
builds use the fixed budget without environment overrides or probe counters.
The `fast-memory-review` application feature labels a separate ordinary DEV
candidate; it does not enable the synthetic benchmark harness.

LinX's private tests found little benefit at 100% app volumes. A 64-app fixture
with all app volumes at 75% filled the original path cache to about 41 MiB;
an 8 MiB budget reduced the recorded retained payload to about 4.8 MiB and
post-close RSS by about 23 MiB in the warm reverse pair. These are workload
measurements, not a GPU/power claim or a claim that Fast beats the default
backend in total memory. Geometry, translation under cache pressure, actual
scroll-back, and closed-window redraw checks passed. Owner review remains
required before changing the release backend.
