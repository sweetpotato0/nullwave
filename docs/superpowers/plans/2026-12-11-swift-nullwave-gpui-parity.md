# Swift Nullwave GPUI Parity Implementation Plan

> **For agentic workers:** Use the current Swift Nullwave application as the reference and verify each surface in the running GPUI client.

**Goal:** Bring the GPUI Nullwave client into one-to-one visual and interaction parity with the Swift Nullwave client.

**Architecture:** Keep GPUI as the application UI and preserve the existing Rust session, terminal, file, and usage modules. Compare the matching Swift view implementations and reproduce their layout, states, data, keyboard behavior, and transitions in the GPUI views.

**Tech Stack:** Rust, GPUI 0.3, SwiftUI reference client, macOS native application bundle.

**Spec:** `mac/WorkbenchApp.swift`, `mac/OneTerminal.swift`, `mac/OneDashboard.swift`, `mac/OneSettings.swift`, `mac/OneFiles.swift`.

## Global Constraints

- Preserve existing uncommitted work in the Swift client and GPUI client.
- Use Swift Nullwave as the sole visual and behavioral acceptance reference.
- Keep the current GPUI version and validate every new GPUI API by building the client.
- Do not mark a surface accepted until its layout, visible states, and principal interactions have been checked in the running app.

---

### Task 1: File workspace parity

**Files:** `gpui-client/src/files.rs`, `mac/OneFiles.swift`

- [ ] Compare project index, file/Git panes, toolbar, editor, syntax highlighting, format/save/reference actions, and resizing.
- [ ] Implement the missing visible states and actions in the GPUI file workspace.
- [ ] Run the Rust tests and open representative source and Markdown files in the GPUI app.

### Task 2: Usage dashboard parity

**Files:** `gpui-client/src/usage.rs`, `mac/OneDashboard.swift`

- [ ] Compare filters, KPI row, trend chart, distribution, composition, quota, heatmap, and session detail list.
- [ ] Reproduce Swift-side aggregation and filtering behavior where the Rust page differs.
- [ ] Verify period, chart mode, project/model filters, search, and refresh in the running app.

### Task 3: Theme and editor preference parity

**Files:** `gpui-client/src/appearance.rs`, `gpui-client/src/views.rs`, `mac/OneSettings.swift`

- [ ] Compare all theme/background choices, typography controls, modal geometry, and settings sections.
- [ ] Match persisted preferences and live updates in the GPUI window.
- [ ] Verify each setting changes the intended surfaces and survives application relaunch.

### Task 4: Overview, transcript, and navigation parity

**Files:** `gpui-client/src/views.rs`, `gpui-client/src/station.rs`, `mac/OneTerminal.swift`, `mac/WorkbenchApp.swift`

- [ ] Match responsive overview grid, preview content, active states, and opening/closing transitions.
- [ ] Match transcript rows, streaming tool activity, approval states, composer behavior, and session metadata.
- [ ] Verify keyboard shortcuts, project/session navigation, overlay dismissal, and focus restoration.

### Task 5: End-to-end acceptance

**Files:** GPUI client and `script/build_and_run.sh`

- [ ] Run formatting, all Rust tests, and a clean release build.
- [ ] Compare the running GPUI window against Swift Nullwave for the same project and session states.
- [ ] Record any remaining differences explicitly before declaring parity complete.
