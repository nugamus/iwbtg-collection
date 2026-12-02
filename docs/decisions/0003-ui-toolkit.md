# 0003: bevy_ui, Bevy's headless widgets, and our shape shader

Status: open. Amended 2026-12-02.

The client UI is built on `bevy_ui`. Nothing in Bevy 0.20 draws the approved look (sheared
panels, glows, the backdrop), so `crates/client/src/ui/` keeps its tokens, fonts and the
`UiMaterial` shape and backdrop shaders.

**Amendment.** Behaviour comes from Bevy 0.20's headless widgets (`bevy_ui_widgets`: button,
slider, checkbox, radio, list box, scroll area, menu, modal dialog) and `bevy_input_focus` (tab
groups, directional navigation, gamepad), which become the only focus model. Our components wrap
them and add the look. `bevy_feathers` is not used (editor look). Text uses only bundled fonts.
