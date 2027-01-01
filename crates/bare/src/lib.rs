//! The browser app as a library, so that its parts can be tested. `main.rs` is the command line on top.
//!
//! `browser` joins the DOM (`bare_html::dom::Document`) to the JavaScript engine (`bare_vex`): `window`,
//! `document`, nodes, events. Read its header for what works and what is gated.

#![allow(type_alias_bounds)]

pub mod browser;
pub mod emulation;
pub mod eng;
pub mod browser_any;
pub mod eng_new;
pub mod js_limits;
pub mod js_num;
mod browser_dom;
mod browser_dom_old;
mod browser_fragment;
mod browser_idb;
pub mod profile;
#[cfg(target_os = "linux")]
pub mod sandbox;
mod font_answers;
pub mod sysfonts;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod profile_owner_tests;
#[cfg(test)]
mod profile_permissions_tests;
mod profile_record;
mod browser_shadow;
mod browser_events;
mod browser_event_path;
mod browser_error_event;
mod browser_anim_event;
mod browser_storage_event;
mod browser_rejection;
#[cfg(test)]
mod browser_rejection_tests;
mod browser_handlers;
#[cfg(test)]
mod browser_handler_tests;
#[cfg(test)]
mod browser_listener_order_tests;
#[cfg(test)]
mod browser_listener_per_target_tests;
mod browser_focus;
mod browser_form;
mod browser_form_names;
mod browser_details;
mod browser_submit;
#[cfg(test)]
mod browser_submit_tests;
pub mod browser_ui;
mod browser_drive;
mod browser_point;
mod browser_uievent;
mod browser_mouse_legacy;
pub mod agent;
pub mod page;
mod page_frame;
pub mod shell;
pub mod visit_log;
pub mod shell_keys;
mod shell_page;
mod shell_draw;
mod shell_view;
mod images;
pub mod fonts;
#[cfg(test)]
mod browser_own_rules_tests;
#[cfg(test)]
mod fonts_api_tests;
#[cfg(test)]
mod fonts_decode_tests;
#[cfg(test)]
mod fonts_frames_tests;
#[cfg(test)]
mod fonts_keep_tests;
#[cfg(test)]
mod fonts_load_tests;
#[cfg(test)]
mod fonts_page_tests;
#[cfg(test)]
mod page_first_frame_tests;
#[cfg(test)]
mod page_ask_fonts_tests;
#[cfg(test)]
mod page_look_ahead_tests;
pub mod control;
pub mod force;
#[cfg(test)]
mod control_drag_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod page_scale_tests;
#[cfg(test)]
mod page_still_tests;
#[cfg(test)]
mod page_still_font_tests;
#[cfg(test)]
mod browser_drawing_mark_tests;
#[cfg(test)]
mod browser_pixels_mark_tests;
#[cfg(test)]
mod session_viewport_tests;
#[cfg(test)]
mod session_window_scale_tests;
#[cfg(test)]
mod page_textarea_wrap_tests;
#[cfg(test)]
mod page_textarea_scroll_tests;
#[cfg(test)]
mod page_pseudo_style_tests;
#[cfg(test)]
mod page_field_order_tests;
#[cfg(test)]
mod page_caret_tests;
#[cfg(test)]
mod browser_abs_table_tests;
#[cfg(test)]
mod browser_abs_center_tests;
#[cfg(test)]
mod browser_rects_pseudo_tests;
#[cfg(test)]
mod browser_rects_fixed_tests;
#[cfg(test)]
mod page_live_events_tests;
#[cfg(test)]
mod page_child_collect_tests;
#[cfg(test)]
mod page_frame_view_tests;
#[cfg(test)]
mod page_live_iframe_tests;
#[cfg(test)]
mod page_live_async_script_tests;
#[cfg(test)]
mod page_live_script_order_tests;
#[cfg(test)]
mod page_live_frame_wait_tests;
#[cfg(test)]
mod page_live_worker_wait_tests;
#[cfg(test)]
mod page_live_sw_wait_tests;
#[cfg(test)]
mod page_live_module_graph_tests;
#[cfg(test)]
mod page_live_module_scripts_tests;
#[cfg(test)]
mod page_live_module_once_tests;
#[cfg(test)]
mod page_live_slow_script_tests;
#[cfg(test)]
mod shell_pages_tests;
#[cfg(test)]
mod shell_view_tests;
#[cfg(test)]
mod shell_ring_tests;
#[cfg(test)]
mod shell_address_tests;
#[cfg(test)]
mod shell_address_paste_tests;
#[cfg(test)]
mod shell_session_tests;
#[cfg(test)]
mod visit_log_tests;
#[cfg(test)]
mod shell_suggest_tests;
#[cfg(test)]
mod shell_bookmark_tests;
#[cfg(test)]
mod shell_file_input_tests;
#[cfg(test)]
mod shell_hsts_tests;
#[cfg(all(test, target_os = "linux"))]
mod sandbox_paths_tests;
#[cfg(all(test, target_os = "linux"))]
mod sandbox_links_tests;
#[cfg(all(test, target_os = "linux"))]
mod sandbox_dirs_tests;
#[cfg(test)]
mod browser_session_load_error_tests;
#[cfg(test)]
mod profile_hsts_first_tests;
#[cfg(test)]
mod shell_keys_tests;
#[cfg(test)]
mod shell_keys_paste_tests;
#[cfg(test)]
mod shell_modes_tests;
#[cfg(test)]
mod shell_focus_grab_tests;
#[cfg(test)]
mod paint_trace_tests;
#[cfg(test)]
mod browser_ui_tests;
#[cfg(test)]
mod browser_ui_mac_key_tests;
#[cfg(test)]
mod browser_ui_word_delete_tests;
#[cfg(test)]
mod browser_ui_host_lines_tests;
mod browser_scroll;
#[cfg(test)]
mod browser_scroll_tests;
#[cfg(test)]
mod browser_form_tests;
#[cfg(test)]
mod browser_form_names_tests;
#[cfg(test)]
mod browser_focus_tests;
#[cfg(test)]
mod browser_focus_scroller_tests;
mod browser_namespace;
mod browser_attr;
mod browser_nodecmp;
mod browser_nodelist;
mod browser_select;
#[cfg(test)]
mod browser_select_tests;
mod browser_controls;
mod browser_textarea;
#[cfg(test)]
mod browser_controls_tests;
#[cfg(test)]
mod browser_form_reads_tests;
#[cfg(test)]
mod browser_observer_caps_tests;
#[cfg(test)]
mod browser_click_layout_tests;
#[cfg(test)]
mod browser_layout_damage_tests;
#[cfg(test)]
mod browser_first_line_still_tests;
#[cfg(test)]
mod browser_transform_move_tests;
#[cfg(test)]
mod browser_motion_quiet_tests;
#[cfg(test)]
mod browser_motion_pairs_tests;
#[cfg(test)]
mod browser_motion_walk_tests;
#[cfg(test)]
mod browser_first_letter_kept_tests;
#[cfg(test)]
mod browser_element_marks_tests;
#[cfg(test)]
mod browser_first_read_tests;
#[cfg(test)]
mod browser_page_bar_tests;
#[cfg(test)]
mod browser_read_layout_again_tests;
#[cfg(test)]
mod browser_kept_read_tests;
#[cfg(test)]
mod browser_frame_damage_tests;
#[cfg(test)]
mod browser_frame_picture_tests;
#[cfg(test)]
mod browser_css_five_tests;
#[cfg(test)]
mod browser_tab_scan_tests;
#[cfg(test)]
mod browser_select_change_tests;
#[cfg(test)]
mod browser_idtab_tests;
mod browser_dataset;
mod browser_sources;
mod browser_abort;
mod browser_editing;
mod browser_xhr;
mod browser_encoding;
mod browser_web;
mod browser_subtle;
#[cfg(test)]
mod browser_subtle_tests;
#[cfg(test)]
mod browser_subtle_hmac_hash_tests;
#[cfg(test)]
mod browser_subtle_ctr_hmac_tests;
#[cfg(test)]
mod browser_subtle_hkdf_hmac_tests;
#[cfg(test)]
mod browser_subtle_rsa_tests;
#[cfg(test)]
mod browser_web_tests;
#[cfg(test)]
mod browser_web_filelist_tests;
#[cfg(test)]
mod browser_web_upload_types_tests;
#[cfg(test)]
mod browser_attr_tests;
#[cfg(test)]
mod browser_id_index_tests;
#[cfg(test)]
mod browser_nodelist_tests;
#[cfg(test)]
mod browser_motion_start_tests;
#[cfg(test)]
mod browser_motion_time_tests;
#[cfg(test)]
mod browser_motion_still_tests;
#[cfg(test)]
mod browser_motion_grid_tests;
#[cfg(test)]
mod browser_motion_list_tests;
#[cfg(test)]
mod browser_web_animations_tests;
#[cfg(test)]
mod browser_aria_tests;
#[cfg(test)]
mod browser_has_work_tests;
#[cfg(test)]
mod browser_dataset_tests;
#[cfg(test)]
mod browser_abort_tests;
#[cfg(test)]
mod browser_editing_tests;
pub mod browser_fetch;
pub mod browser_console;
#[cfg(test)]
mod browser_console_tests;
#[cfg(test)]
mod browser_unsupported_throws_tests;
mod browser_css_ns;
#[cfg(test)]
mod browser_css_ns_tests;
pub mod browser_streams;
#[cfg(test)]
mod browser_streams_tests;
#[cfg(test)]
mod browser_streams_shim_tests;
#[cfg(test)]
mod browser_streams_strategy_tests;
#[cfg(test)]
mod browser_streams_closed_tests;
#[cfg(test)]
mod browser_streams_tee_tests;
#[cfg(test)]
mod browser_datatransfer_tests;
#[cfg(test)]
mod browser_clipboard_keys_tests;
#[cfg(test)]
mod browser_compression_tests;
#[cfg(test)]
mod browser_fetch_tests;
#[cfg(test)]
mod browser_xhr_tests;
#[cfg(test)]
mod browser_idle_gc_tests;
#[cfg(test)]
mod page_idle_wake_tests;
#[cfg(test)]
mod page_idle_busy_tests;
#[cfg(test)]
mod browser_idle_frag_tests;
#[cfg(test)]
mod browser_any_quiet_tests;
#[cfg(test)]
mod browser_xhr_charset_tests;
#[cfg(test)]
mod browser_eventsource_tests;
#[cfg(test)]
mod browser_fetch_stream_tests;
#[cfg(test)]
mod browser_websocket_tests;
#[cfg(test)]
mod browser_websocket_net_tests;
#[cfg(test)]
mod browser_websocket_deflate_tests;
#[cfg(test)]
mod browser_speech_tests;
#[cfg(test)]
mod browser_filereader_tests;
#[cfg(test)]
mod browser_filereader_bytes_tests;
#[cfg(test)]
mod browser_cors_tests;
#[cfg(test)]
mod browser_blob_collect_tests;
#[cfg(test)]
mod browser_fetch_origin_tests;
#[cfg(test)]
mod browser_fetch_cache_tests;
#[cfg(test)]
mod browser_referer_tests;
#[cfg(test)]
mod browser_fetch_integrity_tests;
pub mod browser_navigation;
mod browser_navigation_params;
mod browser_navigation_state;
mod browser_cookie;
mod browser_refresh;
mod browser_navigation_storage;
mod browser_navigation_url;
#[cfg(test)]
mod browser_navigation_url_colon_tests;
#[cfg(test)]
mod browser_navigation_url_protocol_tests;
#[cfg(test)]
mod browser_navigation_tests;
#[cfg(test)]
mod browser_clone_tests;
#[cfg(test)]
mod browser_clone_names_tests;
#[cfg(test)]
mod browser_history_state_cap_tests;
#[cfg(test)]
mod browser_navigation_subclass_tests;
#[cfg(test)]
mod browser_observer_subclass_tests;
#[cfg(test)]
mod browser_namespace_tests;
#[cfg(test)]
mod browser_iframe_tests;
#[cfg(test)]
mod browser_named_tests;
#[cfg(test)]
mod browser_heap_stop_tests;
#[cfg(test)]
mod browser_link_tests;
#[cfg(test)]
mod browser_root_node_tests;
#[cfg(test)]
mod browser_shadow_tests;
#[cfg(test)]
mod browser_shadow_event_tests;
#[cfg(test)]
mod browser_fragment_tests;
#[cfg(test)]
mod browser_fragment_quirks_tests;
#[cfg(test)]
mod browser_tests;
#[cfg(test)]
mod browser_new_tests;
#[cfg(test)]
mod browser_events_gc_tests;
pub mod browser_platform;
mod browser_platform_class;
mod browser_platform_query;
mod browser_scheduler;
mod browser_worker;
mod browser_sw;
mod sw_hub;
mod cache_store;
mod cache_log;
mod browser_caches;
pub use cache_store::{CacheEntry, SavedCache};
mod browser_notification;
mod browser_geolocation;
pub use browser_notification::{NotificationAction, NotificationEvent, NotificationInfo};
pub use sw_hub::SavedReg;
mod browser_wasm;
#[cfg(test)]
mod browser_wasm_tests;
#[cfg(test)]
mod browser_wasm_streaming_tests;
#[cfg(test)]
mod browser_string_index_tests;
#[cfg(test)]
mod browser_wasm_memory_tests;
#[cfg(test)]
mod browser_wasm_clone_tests;
#[cfg(test)]
mod browser_web_navigator_tests;
#[cfg(test)]
mod resources_fetch_metadata_tests;
mod browser_broadcast;
mod browser_mse;
mod browser_mse_buffer;
mod browser_perf;
mod browser_html;
mod browser_html_members;
mod browser_reflect;
mod browser_table;
mod browser_selection;
#[cfg(test)]
mod browser_selection_tests;
#[cfg(test)]
mod browser_scheduler_tests;
#[cfg(test)]
mod browser_scheduler_string_tests;
#[cfg(test)]
mod browser_worker_tests;
#[cfg(test)]
mod browser_date_tests;
#[cfg(test)]
mod browser_web_api_tests;
#[cfg(test)]
mod browser_slider_tests;
#[cfg(test)]
mod browser_gaps_tests;
#[cfg(test)]
mod browser_flex_min_height_tests;
#[cfg(test)]
mod browser_scrollbar_none_tests;
#[cfg(test)]
mod browser_animation_list_tests;
#[cfg(test)]
mod browser_animation_time_tests;
#[cfg(test)]
mod browser_query_item_tests;
#[cfg(test)]
mod browser_text_reads_tests;
#[cfg(test)]
mod browser_class_index_tests;
#[cfg(test)]
mod browser_name_index_tests;
#[cfg(test)]
mod browser_list_iter_tests;
#[cfg(test)]
mod browser_point_bounds_tests;
#[cfg(test)]
mod browser_style_media_tests;
#[cfg(test)]
mod browser_radio_group_tests;
#[cfg(test)]
mod browser_owner_document_tests;
#[cfg(test)]
mod browser_caches_tests;
#[cfg(test)]
mod browser_sw_tests;
#[cfg(test)]
mod browser_loader_queue_tests;
#[cfg(test)]
mod browser_loader_data_tests;
#[cfg(test)]
mod browser_loader_collect_tests;
#[cfg(test)]
mod browser_link_sheet_tests;
#[cfg(test)]
mod browser_perf_detail_tests;
#[cfg(test)]
mod browser_perf_marks_tests;
#[cfg(test)]
mod browser_clone_host_tests;
#[cfg(test)]
mod browser_idb_tx_tests;
#[cfg(test)]
mod browser_idb_binary_key_tests;
#[cfg(test)]
mod browser_events_count_tests;
#[cfg(test)]
mod browser_idb_tx_order_tests;
#[cfg(test)]
mod browser_idb_cursor_tests;
#[cfg(test)]
mod browser_idb_store_tests;
#[cfg(test)]
mod profile_record_tests;
#[cfg(test)]
mod browser_idb_many_requests_tests;
#[cfg(test)]
mod browser_idb_commit_task_tests;
#[cfg(test)]
mod browser_idb_reread_tests;
#[cfg(test)]
mod browser_idb_log_tests;
#[cfg(test)]
mod browser_idb_log_rows_tests;
#[cfg(test)]
mod browser_idb_worker_tests;
pub mod resources;
mod browser_loader;
pub mod browser_doc_file;
pub mod browser_doc_url;
mod browser_shims;
mod browser_websocket;
mod browser_webrtc;
#[cfg(test)]
mod browser_child_referer_tests;
#[cfg(test)]
mod browser_form_origin_tests;
#[cfg(test)]
mod browser_link_button_tests;
#[cfg(test)]
mod browser_observer_enumerable_tests;
#[cfg(test)]
mod browser_child_form_target_tests;
#[cfg(test)]
mod browser_css_has_tests;
#[cfg(test)]
mod browser_mutation_nodelist_tests;
#[cfg(test)]
mod browser_webrtc_tests;
#[cfg(test)]
mod browser_webrtc_stream_tests;
#[cfg(test)]
mod browser_webaudio_tests;
#[cfg(test)]
mod browser_permissions_mic_tests;
#[cfg(test)]
mod browser_webrtc_direction_tests;
#[cfg(test)]
mod browser_webrtc_video_tests;
#[cfg(test)]
mod browser_webrtc_remote_video_tests;
#[cfg(test)]
mod browser_selector_chain_tests;
#[cfg(test)]
mod browser_webrtc_ssrc_msid_tests;
mod browser_gaps;
pub use browser_loader::{CssStats, Fatal, Input, Intercept, NavStop, PageConfig, PageLimits, PageResult, Stop};
pub mod browser_session;
pub mod downloads;
pub use downloads::{Download, DownloadState, Downloads};
pub use emulation::{Emulation, FakeMicrophone, Geo};
#[cfg(test)]
mod browser_any_stats_tests;
#[cfg(test)]
mod browser_session_tests;
#[cfg(test)]
mod browser_routes_tests;
#[cfg(test)]
mod browser_stream_tests;
#[cfg(test)]
mod browser_loader_feed_wait_tests;
#[cfg(test)]
mod browser_loader_feed_tests;
#[cfg(test)]
mod browser_loader_feed_source_tests;
#[cfg(test)]
mod browser_loader_write_tests;
#[cfg(test)]
mod browser_loader_tests;
#[cfg(test)]
mod browser_perf_nav_fields_tests;
#[cfg(test)]
mod browser_loader_trackers_tests;
#[cfg(test)]
mod browser_current_script_tests;
#[cfg(test)]
mod browser_canvas_tests;
#[cfg(test)]
mod browser_canvas_textmetrics_tests;
#[cfg(test)]
mod browser_gradient_tests;
#[cfg(test)]
mod browser_canvas_size_tests;
#[cfg(test)]
mod browser_canvas_raster_tests;
#[cfg(test)]
mod browser_canvas_path_tests;
#[cfg(test)]
mod browser_canvas_images_tests;
#[cfg(test)]
mod browser_canvas_jpeg_tests;
#[cfg(test)]
mod browser_platform_gc_change_tests;
#[cfg(test)]
mod browser_platform_tests;
#[cfg(test)]
mod emulation_geolocation_tests;
#[cfg(test)]
mod emulation_locale_tests;
#[cfg(test)]
mod emulation_media_tests;
#[cfg(test)]
mod emulation_touch_tests;
mod browser_style;
mod browser_style_block;
pub mod browser_computed;
mod sheet_pieces;
mod browser_used;
pub mod browser_geometry;
pub mod browser_motion;
pub mod browser_resize;
mod browser_element;
mod browser_frame;
mod browser_idle;
mod browser_idle_frag;
mod browser_intersection;
mod browser_walker;
mod browser_range;
mod browser_reclaim;
mod browser_rects;
mod browser_chardata;
mod browser_lazy;
mod browser_implementation;
mod browser_perf_observer;
mod browser_mutation;
mod browser_custom;
mod browser_scoped;
#[cfg(test)]
mod browser_scoped_tests;
mod browser_face;
mod browser_geom;
mod browser_aria;
mod browser_basics;
mod browser_fontface; mod browser_fonts; mod fonts_link;
#[cfg(test)] mod browser_fonts_tests;
mod browser_matrix;
#[cfg(test)]
mod browser_custom_tests;
#[cfg(test)]
mod browser_topic_tests;
#[cfg(test)]
mod browser_drive_tests;
#[cfg(test)]
mod browser_point_tests;
#[cfg(test)]
mod browser_uievent_tests;
#[cfg(test)]
mod browser_uievent_wheel_tests;
#[cfg(test)]
mod browser_mouse_legacy_tests;
#[cfg(test)]
mod browser_raf_tests;
#[cfg(test)]
mod browser_idle_tests;
#[cfg(test)]
mod browser_element_tests;
#[cfg(test)]
mod browser_element_click_check_tests;
#[cfg(test)]
mod browser_textarea_autosize_tests;
#[cfg(test)]
mod browser_element_nonce_tests;
mod browser_elements;
mod browser_canvas;
mod browser_svg;
mod browser_slot;
mod browser_media;
/// The window turns it on: media elements play their sound.
pub use browser_media::SOUND as MEDIA_SOUND;
mod browser_img;
#[cfg(test)]
mod browser_img_tests;
#[cfg(test)]
mod browser_img_added_tests;
#[cfg(test)]
mod browser_base_tests;
#[cfg(test)]
mod images_accept_tests;
#[cfg(test)]
mod images_blob_url_tests;
#[cfg(test)]
mod images_lazy_tests;
#[cfg(test)]
mod images_loading_tests;
#[cfg(test)]
mod images_together_tests;
#[cfg(test)]
mod images_lazy_look_tests;
#[cfg(test)]
mod images_srcset_tests;
#[cfg(test)]
mod browser_media_tests;
#[cfg(test)]
mod browser_chardata_ifaces_tests;
#[cfg(test)]
mod browser_chardata_append_tests;
#[cfg(test)]
mod browser_table_edges_tests;
#[cfg(test)]
mod browser_range_text_tests;
#[cfg(test)]
mod browser_mse_source_tests;
#[cfg(test)]
mod browser_mse_buffer_tests;
#[cfg(test)]
mod browser_media_play_tests;
#[cfg(test)]
mod browser_media_frame_tests;
#[cfg(test)]
mod browser_anim_event_tests;
#[cfg(test)]
mod browser_storage_event_tests;
#[cfg(test)]
mod browser_elements_tests;
#[cfg(test)]
mod browser_font_family_tests;
#[cfg(test)]
mod browser_perf_timing_tests;
#[cfg(test)]
mod browser_work_bound_tests;
#[cfg(test)]
mod browser_mutation_tests;
#[cfg(test)]
mod browser_mutation_delivery_tests;
#[cfg(test)]
mod browser_intersection_tests;
#[cfg(test)]
mod browser_vitals_tests;
#[cfg(test)]
mod browser_vitals_step_tests;
#[cfg(test)]
mod browser_sticky_tests;
#[cfg(test)]
mod browser_sticky_inline_tests;
#[cfg(test)]
mod browser_baseline_tests;
#[cfg(test)]
mod browser_valign_tests;
#[cfg(test)]
mod browser_aspect_tests;
#[cfg(test)]
mod browser_ratio_text_tests;
#[cfg(test)]
mod browser_ratio_width_tests;
#[cfg(test)]
mod browser_svg_flex_ratio_tests;
#[cfg(test)]
mod browser_svg_em_size_tests;
#[cfg(test)]
mod browser_cssfix_tests;
#[cfg(test)]
mod browser_computed_num_tests;
#[cfg(test)]
mod browser_storage_tests;
#[cfg(test)]
mod browser_storage_items_tests;
#[cfg(test)]
mod browser_cookie_tests;
#[cfg(test)]
mod browser_cookie_http_tests;
#[cfg(test)]
mod browser_svg_tests;
#[cfg(test)]
mod browser_walker_tests;
#[cfg(test)]
mod browser_range_tests;
#[cfg(test)]
mod browser_owners_tests;
#[cfg(test)]
#[cfg(test)]
mod browser_session_vex_default_tests;
#[cfg(test)]
mod browser_reclaim_tests;
#[cfg(test)]
mod browser_reclaim_custom_tests;
#[cfg(test)]
mod browser_dom_text_bound_tests;
#[cfg(test)]
mod browser_count_caps_tests;
#[cfg(test)]
mod browser_resize_tests;
#[cfg(test)]
mod browser_live_sites_tests;
#[cfg(test)]
mod browser_has_state_tests;
#[cfg(test)]
mod browser_resize_device_box_tests;
#[cfg(test)]
mod browser_geometry_tests;
#[cfg(test)]
mod browser_used_shared_tests;
#[cfg(test)]
mod browser_used_font_tests;
#[cfg(test)]
mod browser_geom_tests;
#[cfg(test)]
mod browser_computed_tests;
#[cfg(test)]
mod browser_container_tests;
#[cfg(test)]
mod browser_computed_chain_tests;
#[cfg(test)]
mod browser_computed_shared_tests;
#[cfg(test)]
mod browser_computed_frame_tests;
#[cfg(test)]
mod browser_computed_sheet_tests;
#[cfg(test)]
mod browser_sheet_list_tests;
#[cfg(test)]
mod browser_sheet_growth_tests;
#[cfg(test)]
mod browser_far_text_tests;
#[cfg(test)]
mod browser_finds_tests;
#[cfg(test)]
mod browser_nodelist_tree_tests;
#[cfg(test)]
mod sheet_pieces_tests;
#[cfg(test)]
mod browser_tree_rules_tests;
#[cfg(test)]
mod browser_shared_shadow_tests;
#[cfg(test)]
mod browser_computed_radius_tests;
#[cfg(test)]
mod browser_computed_text_overflow_tests;
#[cfg(test)]
mod browser_computed_line_clamp_tests;
#[cfg(test)]
mod browser_rects_turn_tests;
#[cfg(test)]
mod browser_rects_warp_tests;
#[cfg(test)]
mod browser_rects_index_tests;
#[cfg(test)]
mod browser_computed_transform_origin_tests;
#[cfg(test)]
mod browser_computed_hidden_tests;
#[cfg(test)]
mod browser_computed_index_tests;
#[cfg(test)]
mod browser_computed_isolation_tests;
#[cfg(test)]
mod browser_computed_pseudo_tests;
#[cfg(test)]
mod browser_computed_dash_tests;
#[cfg(test)]
mod browser_computed_media_pending_tests;
#[cfg(test)]
mod browser_generated_tests;
#[cfg(test)]
mod browser_rule_share_tests;
#[cfg(test)]
mod browser_style_tests;
#[cfg(test)]
mod browser_style_svg_tests;
#[cfg(test)]
mod browser_style_effects_tests;
#[cfg(test)]
mod browser_style_box_shadow_tests;
#[cfg(test)]
mod browser_resume_tests;
#[cfg(test)]
mod browser_survive_tests;
#[cfg(test)]
mod browser_task_aborts_tests;
#[cfg(test)]
mod browser_survive_vex_tests;
#[cfg(test)]
mod browser_settle_tests;
#[cfg(test)]
mod browser_scheduler_idle_tests;

mod browser_cssom;
#[cfg(test)]
mod browser_cssom_tests;
#[cfg(test)]
mod browser_cssom_owned_tests;
#[cfg(test)]
mod browser_cssom_lazy_tests;
#[cfg(test)]
mod browser_cssom_layer_tests;
#[cfg(test)]
mod browser_dialog_modal_tests;
#[cfg(test)]
mod browser_domparser_move_tests;
#[cfg(test)]
mod browser_domparser_xhtml_tests;
#[cfg(test)]
mod browser_domparser_xml_tests;
#[cfg(test)]
mod browser_dir_title_tests;
#[cfg(test)]
mod browser_notification_tests;
#[cfg(test)]
mod browser_notification_permission_tests;
#[cfg(test)]
mod browser_notification_show_tests;
#[cfg(test)]
mod browser_notification_click_tests;
#[cfg(test)]
mod browser_notification_actions_tests;
#[cfg(test)]
mod sw_hub_gone_tests;
#[cfg(test)]
mod browser_sw_register_tests;
#[cfg(test)]
mod browser_sw_lifecycle_tests;
#[cfg(test)]
mod browser_sw_message_tests;
#[cfg(test)]
mod browser_sw_notification_tests;
#[cfg(test)]
mod browser_sw_fetch_tests;
#[cfg(test)]
mod browser_sw_navigate_tests;
#[cfg(test)]
mod browser_sw_fetchnav_tests;
#[cfg(test)]
mod browser_caches_store_tests;
#[cfg(test)]
mod cache_store_profile_tests;
#[cfg(test)]
mod cache_log_crash_tests;
#[cfg(test)]
mod cache_store_profile_random_tests;
#[cfg(test)]
mod browser_background_tests;
#[cfg(test)]
mod browser_closing_frames_tests;
#[cfg(test)]
mod browser_create_document_tests;
#[cfg(test)]
mod browser_input_target_ranges_tests;

mod browser_frames;
mod browser_child;
#[cfg(test)]
mod browser_child_tests;
#[cfg(test)]
mod browser_child_blob_tests;
#[cfg(test)]
mod browser_child_srcdoc_tests;
#[cfg(test)]
mod browser_child_nested_tests;
#[cfg(test)]
mod browser_child_sibling_tests;
#[cfg(test)]
mod agent_open_tests;
#[cfg(test)]
mod browser_doc_blank_tests;
#[cfg(test)]
mod browser_doc_data_tests;
#[cfg(test)]
mod browser_doc_file_tests;
#[cfg(test)]
mod browser_doc_file_subres_tests;
#[cfg(test)]
mod browser_doc_nav_tests;
#[cfg(test)]
mod browser_broadcast_pages_tests;
#[cfg(test)]
mod browser_message_queue_gc_tests;
#[cfg(test)]
mod browser_worker_run_tests;
#[cfg(test)]
mod browser_worker_port_transfer_tests;
#[cfg(test)]
mod browser_script_names_tests;
#[cfg(test)]
mod browser_worker_scope_tests;
#[cfg(test)]
mod browser_worker_import_tests;
#[cfg(test)]
mod browser_worker_gc_tests;
#[cfg(test)]
mod browser_worker_fetch_upload_tests;
mod browser_remote_window;
mod browser_popup;
mod browser_port_hub;

#[cfg(test)]
mod browser_steps_tests;

#[cfg(test)]
mod browser_basics_tests;
#[cfg(test)]
mod browser_window_close_tests;
#[cfg(test)]
mod browser_broadcast_tests;

#[cfg(test)] mod browser_domexception_tests;

#[cfg(test)]
mod browser_rellist_tests;
#[cfg(test)]
mod browser_sandbox_tests;
#[cfg(test)]
mod browser_transition_tests;
#[cfg(test)]
mod browser_transition_all_tests;
#[cfg(test)]
mod browser_motion_batch_tests;
#[cfg(test)]
mod browser_scroll_snap_tests;
#[cfg(test)]
mod browser_motion_draw_tests;

#[cfg(test)]
mod browser_shared_wait_tests;

#[cfg(test)]
mod browser_threaded_worker_tests;
#[cfg(test)]
mod browser_worker_filereadersync_tests;
#[cfg(test)]
mod browser_lazy_names_tests;
#[cfg(test)]
mod browser_lazy_miss_tests;
#[cfg(test)]
mod browser_worker_thread_live_tests;
