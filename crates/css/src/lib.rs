//! CSS: turn style sheets into rules, and rules into the style of each element.

pub mod at_rules;
pub mod calc;
pub mod cascade;
pub mod color;
mod colors;
pub mod container;
pub mod content;
pub mod counters;
pub mod families;
pub mod font_face;
pub mod font_set;
pub mod modern_color;
mod relative_color;
#[cfg(test)]
mod generated_moved_tests;
#[cfg(test)]
mod shadow_generated_tests;
#[cfg(test)]
mod restyle_inherit_tests;
#[cfg(test)]
mod restyle_part_tests;
#[cfg(test)]
mod restyle_state_tests;
#[cfg(test)]
mod restyle_form_tests;
#[cfg(test)]
mod style_pairs_tests;
#[cfg(test)]
mod at_rules_calc_tests;
#[cfg(test)]
mod relative_color_tests;
#[cfg(test)]
mod lang_tests;
#[cfg(test)]
mod var_names_tests;
pub mod form;
pub mod generated;
pub mod gradient;
#[cfg(test)]
mod gradient_tests;
#[cfg(test)]
mod gradient_fine_tests;
#[cfg(test)]
mod gradient_webkit_tests;
pub mod flow;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod light_dark_tests;
pub mod grid;
pub mod hints;
pub mod matching;
pub mod motion;
pub mod parser;
pub mod path;
pub mod rare;
#[cfg(test)]
mod anchor_values_tests;
#[cfg(test)]
mod rare_tests;
#[cfg(test)]
mod display_controls_tests;
#[cfg(test)]
mod font_size_family_tests;
#[cfg(test)]
mod rare_font_lists_tests;
pub mod rule_cache;
pub mod shapes;
pub mod source_size;
#[cfg(test)]
mod source_size_tests;
mod system;
mod scan;
mod has_answers;
mod places;
#[cfg(test)]
mod places_tests;
#[cfg(test)]
mod has_answers_tests;
mod has_names;
#[cfg(test)]
mod has_names_tests;
#[cfg(test)]
mod has_nested_tests;
#[cfg(test)]
mod rare_class_tests;
#[cfg(test)]
mod parent_key_tests;
#[cfg(test)]
mod is_key_tests;
pub mod selector;
#[cfg(test)]
mod calc_infinity_tests;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
mod families_tests;
#[cfg(test)]
mod font_api_tests;
#[cfg(test)]
mod font_face_tests;
#[cfg(test)]
mod font_set_tests;
#[cfg(test)]
mod font_shapes_tests;
#[cfg(test)]
mod font_units_tests;
#[cfg(test)]
mod font_change_tests;
#[cfg(test)]
mod hints_quirks_tests;
#[cfg(test)]
mod selector_eof_tests;
#[cfg(test)]
mod hidden_shadow_tests;
#[cfg(test)]
mod root_vars_tests;
#[cfg(test)]
mod shadow_tests;
#[cfg(test)]
mod transform_origin_tests;
#[cfg(test)]
mod values_clip_tests;
#[cfg(test)]
mod values_grid_gap_tests;
#[cfg(test)]
mod list_math_tests;
#[cfg(test)]
mod values_cap_tests;
#[cfg(test)]
mod values_translate_calc_tests;
pub mod mix;
pub mod tokenizer;
pub mod transform;
pub mod urls;
pub mod values;
pub mod var;
pub mod wide;
// `pub mod` makes the module visible to other crates: `bare_css::tokenizer`.
#[cfg(test)]
mod matching_has_tests;
#[cfg(test)]
mod matching_chain_tests;
