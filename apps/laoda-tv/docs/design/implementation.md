# Cinema home implementation history

Current design reference: [Universal Language v2.2](../../../../docs/design/universal-language-v2-ios/README.md). The former standalone TV proposal has been removed. The notes below describe the existing implementation history, not the current design specification.

0.2.0 follows the user-approved structure: movies, TV series, library, videos. Search, settings, account and clock appear on the right. There is no My tab or common-app shelf. All apps and the Xiaomi desktop remain accessible inside settings.

0.2.1 removes the active underline. Active tab text is drawn at 1.25x size around its normal text baseline, preserving the typeface weight, layout and hit area. The focused tab retains a background fitted to its actual glyph bounds for orientation; tab spacing is compact. Focus movement activates the corresponding page without requiring confirmation and without stealing focus from the header. Down enters the current page; Up returns to its tab. Runtime evidence: docs/validation/tabs-focus-smoke.json.

The home screen uses a solid dark background. Navigation, labels, controls and focus feedback use native Android views.

The six reference titles are local showcase data, not a live catalog, personal recommendations or watch history. TV-series and video tabs are entry pages. Playback and account management still open the existing com.laoda.kuaipao app. API, session and native playback migration are outside this UI change.

Device validation: docs/validation/cinema-ui-smoke.json. All tested interactions passed; current PSS 49,118 KiB, which is a snapshot rather than a fixed memory budget. The manually confirmed Home preferences were unchanged by installation and UI tests.

0.2.2 refines the active text to 1.2x (same typeface weight) and doubles focus-highlight padding from 6dp to 12dp on every side. Fixed tab spacing is preserved; the header allows the larger highlight to draw without clipping. Runtime evidence: docs/validation/tabs-padding-update.json.

0.2.3 restores the original 0.2.0 tab behavior at the user's request: fixed 18sp text, active white underline, original focus background and confirmation-to-switch. The BaselineTabView experiment is removed. The movie home layout and all four sections remain intact. Evidence: docs/validation/tabs-restored.json.

0.2.4 preserves the original tab appearance while clamping LEFT at Movies and retaining header focus after tab confirmation. Only DOWN enters the current page. Runtime evidence: docs/validation/tab-focus-retention.json.
