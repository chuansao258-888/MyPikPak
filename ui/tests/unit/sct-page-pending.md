# Assertions on the panel for many works that belong to the page 刮削 (lane A2) and the ball (lane C)

SCT-7 and D5 took the panel for many works, its header button and its card away. The state behind each line is still tested
(file in brackets). What is listed here is the part on the screen: put each line back as a test of the page, then delete it here.

| Test (before) | Assertion | Rule |
|---|---|---|
| ui77_retry_all_from_two_failures_on_and_the_footer_of_a_mixed_list | from two failures on 「N 部失败」 with 全部重试, one `retryPreview` with all failed ids; 全选 ticks and unticks | UI-77 |
| ui77_a_work_that_was_not_found_is_named_and_can_be_asked_again | 「2 部失败或未找到」 when one of them was not found; a matched row has no button | UI-77 |
| ui77_a_running_look_up_offers_no_select_all_before_a_row_can_be_chosen | no 全选 while no row can be chosen | UI-77 |
| ui84_a_list_below_the_visible_area_counts_all_its_rows_as_more; h0_l17_hidden_row_count_tracks_the_visible_area; guard h0_l17 (`mp-scrape-more`, `text.more`) | a list that is cut off says so; decide with `useWindowedList` (nothing else counts hidden rows) | H0-L17, UI-84 |
| lib_b33_a_large_result_list_renders_only_the_visible_rows | 2,879 works: more than 0 and fewer than 60 rows in the document, the space below is held, total 「2,879」 | LIB-B33, `sct_perf_open` |
| lib_b33_close_keeps_the_job_running_and_view_results_loads_every_page (state: library-scrape-wait) | 「正在查找 0 / 2」, 「已匹配 0 部」, the hint that the look-up goes on | LIB-B33 |
| lib_b33_stop_asks_nothing_when_no_result_is_waiting (state: `lookup.dropCount` 0) | 停止 without a result sends the stop at once, no dialog | LIB-B33, SCT-4 f |
| lib_b33_stop_confirms_and_says_how_many_results_would_be_dropped (state: `lookup.dropCount`) | dialog 「停止查找？」 with the number of results; 取消 sends nothing; 停止 sends it | LIB-B33, SCT-4 f |
| lib_b71_finished_lookup_hides_stop_and_hint_and_unifies_total_after_partial_write (state: library-scrape-wait) | finished: 「查找完成 5 / 5」, no hint, no 停止, 放弃结果 can be used | LIB-B71, SCT-4 f |
| lib_b71_finished_card_discard_results_confirms_cancels_and_confirms_with_enter | dialog 「放弃查找结果？」 with the number, focus on 放弃, 取消 keeps all, Enter confirms | LIB-B71, KBD-2 |
| kbd_2_stop_confirmation_enter_confirms_yes | focus on 停止 in the dialog, Enter sends one stop | KBD-2 |
| lib_b67_a_running_and_a_failed_write_are_named_before_results_that_wait (state: library-scrape-wait) | one secondary button at a time: writing, then look-up, then results | LIB-B67, SCT-4 f |
| lib2_3_progress_button_lists_ops, h0_l01_* (state: lib2-scrape, h0-ha) | an unfinished write is a row with 重试 and 放弃; 全部重试 and 全部放弃 above the list | LIB2-3, H0-L01, SCT-5 |
| lib_b33c_popover_lists_at_most_fifty_works_failed_first (state: `progressRows`, `progressHidden`) | the ball: 50 rows and 「还有 1,950 部」 | LIB-B33c, SCT-6 |
| LC-21/LC-22/LC-14 (state: lib2-scrape) | the row of an unfinished write is named by number and title or folder, never by an id; no 全部重试 with a single failure | LC-14, UI-77 |
| spc_b04_library_progress_popover_shows_the_space_notice (state: spc-library) | 「云盘空间不足，1 部作品未写入」 with 查看空间; the page goes into `SPACE_PLACES` of guards/spc-space.test.ts in place of `ScrapeProgress.tsx` | SPC-B04, SCT-5 |
| spc2_8_library_progress_popover_hides_the_generic_error_when_the_space_notice_shows | no 「操作失败，请重试」 beside the space notice | SPC2-8 |
| lib2_3_progress_compact_viewport_uses_named_icon_button | at the compact width a button without text keeps its name (the 整理 entry has this test in lib-organize) | LIB2-3 |
