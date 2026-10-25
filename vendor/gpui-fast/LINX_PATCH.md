# Experimental LinX patch to GPUI Fast 0.1.10

Base: official crates.io archive SHA256 f539554aee0e994d84014d99e85f3923db613a62a94f248a6559e628bbb0b0be. Original Apache-2.0 license and notices preserved.

Only the inactive list-layout node budget from Jawjack is ported: src/fast/layout.rs, src/fast/mod.rs, and new src/fast/layout_budget.rs. No Jawjack-specific window, text, accessibility or control hooks are imported. Active nodes remain protected; unused nodes are bounded relative to the claimed tree, newer entries preferred, subject to the existing 240-frame age cap.

This is opt-in through the LinX gpui-fast feature; it is not enabled in normal releases. Evaluate LinX workloads independently before adoption.
