# Clippy pedantic: what is allowed and why

`cargo clippy --workspace --all-targets -- -W clippy::pedantic` is not part of the gate (`-D warnings` is, and is clean). This lists the pedantic lints that fire, how often (unique sites, T77 sweep), and why they stay. Lints that pointed to a real problem were fixed; see the T77 report. `Cargo.toml` and the workspace lint table are unchanged and no `#![allow]` was added.

| Lint | Sites | Why it is allowed |
|---|---:|---|
| `cast_lossless` | 1284 | widening casts (`u8 as u32`, `f32 as f64`); never lossy, `From` adds noise |
| `cast_possible_truncation` | 968 | f32/f64 to int saturates in Rust; register, pitch, tick and pixel values are bounded by construction (0..=255 registers, 16-bit addresses, MAX_SONG_TICKS); u32 audio-frame counts fit |
| `must_use_candidate` | 833 | style; no caller ignores these results |
| `unreadable_literal` | 610 | hardware constants (register masks, LFSR seeds, clock rates) read better as written |
| `cast_precision_loss` | 593 | integer to float for audio/pixel maths; values far below 2^24 (f32) or 2^53 (f64) |
| `cast_sign_loss` | 415 | negative inputs are clamped or `.max(0)` first, or float-to-unsigned (saturating); register values are 0..=255 |
| `many_single_char_names` | 202 | DSP and 6502 code (a, x, y, l, r, t) follows the textbook names |
| `doc_markdown` | 158 | style; identifiers in docs without backticks |
| `redundant_closure_for_method_calls` | 86 | style |
| `cast_possible_wrap` | 82 | lane counts, row counts, tick deltas and 16-bit addresses to i32/i64; all far below the signed max (checked, see the sweep notes) |
| `float_cmp` | 73 | exact compares are change detection on stored values (previous gain, pan, bpm, window size) or sentinels (limit == 1.0); an epsilon would change audio or redraw behaviour |
| `missing_errors_doc` | 54 | style; errors are documented by their type |
| `map_unwrap_or` | 53 | style |
| `too_many_lines` | 49 | long UI build functions and the engine's code generator; splitting adds no safety |
| `format_push_string` | 37 | style; not a hot path |
| `default_trait_access` | 34 | style |
| `wildcard_imports` | 29 | `use super::*` in tests, `theme::tokens::*` design tokens |
| `similar_names` | 26 | style (l/r, lo/hi pairs) |
| `explicit_iter_loop` | 24 | style |
| `assert_is_empty` | 24 | style in tests |
| `return_self_not_must_use` | 24 | builder methods; ignoring the result is a compile-time visible no-op |
| `single_match_else` | 23 | style |
| `missing_panics_doc` | 23 | style; panics are internal invariants |
| `inline_always` | 21 | the 6502 core's per-cycle helpers (cpu6502/mod.rs): measured hot path, the attribute is deliberate (PERF.md); leaving it keeps rendered samples identical |
| `items_after_statements` | 18 | local consts/fns next to their only use; not confusing here |
| `enum_glob_use` | 16 | `use Kind::*` in match-heavy functions |
| `assigning_clones` | 16 | style |
| `manual_midpoint` | 15 | all floats (`0.5 * (l + r)`, `(a + b) / 2.0`): cannot overflow; `f32::midpoint` could change rounding, so audio-path ones stay |
| `match_same_arms` | 14 | checked each: grouped by meaning (e.g. Peak vs Clip reset), none hides a mistake |
| `if_not_else` | 13 | style |
| `needless_pass_by_value` | 13 | `Arc`s moved into a thread (host.rs) and `Signals` (a Copy bundle of handles) in UI builders |
| `large_types_passed_by_value` | 13 | `Signals` (512 B of Copy reactive handles) is passed by value by design across the UI; a preset `const fn` builds a value in place |
| `uninlined_format_args` | 11 | style |
| `decimal_bitwise_operands` | 10 | style |
| `stable_sort_primitive` | 10 | style; sort size is tiny |
| `struct_excessive_bools` | 9 | flag structs for UI state and menu enablement |
| `cloned_instead_of_copied` | 9 | style |
| `range_plus_one` | 9 | style |
| `semicolon_if_nothing_returned` | 8 | style |
| `large_stack_arrays` | 7 | fixed 2^n tables (BLEP kernel, 64 KiB 6502 memory, ROM images); stack use is a one-off, not recursive |
| `trivially_copy_pass_by_ref` | 7 | style; `&self`-shaped helpers on small enums |
| `manual_assert_eq` | 6 | style in tests |
| `ignored_unit_patterns` | 5 | style |
| `unused_self` | 5 | methods kept on the type for a uniform interface |
| `nonminimal_bool` | 5 | asserts and flag logic written to read like the rule they state |
| `case_sensitive_file_extension_comparisons` | 4 | example tools, lower-case names only |
| `unnested_or_patterns` | 3 | style |
| `maybe_infinite_iter` | 3 | `(1..).find(..)` for the first free name; ends at the first unused number |
| `unchecked_time_subtraction` | 2 | fixed (both sites, now 0) |
| `ignore_without_reason` | 2 | style on the two ignore attributes in tests (not touched: the hub owns skipped tests) |
| `format_collect` | 2 | style |
| `implicit_clone` | 2 | style |
| `bool_to_int_with_if` | 1 | style |
| `struct_field_names` | 1 | style |
| `comparison_chain` | 1 | test kit |
| `manual_is_variant_and` | 1 | style |
| `overly_complex_bool_expr` | 1 | fixed (menus.rs, now 0) |
| `needless_continue` | 1 | style |
| `match_wildcard_for_single_variants` | 1 | style |
| `elidable_lifetime_names` | 1 | style |
| `naive_bytecount` | 1 | test only |
| `needless_raw_string_hashes` | 1 | style |
| `single_char_pattern` | 1 | style |
| `manual_string_new` | 1 | style |

Total: 5974 unique sites (the raw count, 6,121 on main, counts shared code once per target it is built for).
