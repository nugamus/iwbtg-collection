# UI test scenarios

Test layer 3 (`cargo xtask test ui`) runs every `*.toml` here headless: it opens a scene from
`crates/client/src/testkit/scenes.rs` (the real screen and its real plugins), then runs the steps
at each size. The format is documented at the top of `crates/client/src/testkit/scenario.rs`.

A scenario with `xfail = "why"` records a known bug: it must fail until the bug is fixed, and the
run fails when it starts passing, so the fix also removes the `xfail` line.

`goldens/linux/` holds the rendered pictures for test layer 4 (`cargo xtask test shots`), made on
Mesa lavapipe by the nightly workflow (`gh workflow run nightly.yml -f bless=true`, then commit the
`ui-goldens` artifact here). Local runs on other systems compare with a baseline under
`target/uitest/baseline/<lane>/`: run `cargo xtask test shots --bless` before a change and
`cargo xtask test shots` after it.
