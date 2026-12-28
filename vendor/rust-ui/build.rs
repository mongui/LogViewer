//! Turns the `egui-0_NN` feature into `cfg` flags: `rust_ui_egui = "NN"`, which picks the egui
//! crate in `lib.rs`, and `egui_ge_0_26` … `egui_ge_0_38`, which `src/compat.rs` uses to pick
//! the right API.

const OLDEST: u32 = 25;
const NEWEST: u32 = 38;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let versions = || OLDEST..=NEWEST;
    let values: Vec<String> = versions().map(|v| format!("\"{v}\"")).collect();
    println!("cargo:rustc-check-cfg=cfg(rust_ui_egui_selected)");
    println!(
        "cargo:rustc-check-cfg=cfg(rust_ui_egui, values({}))",
        values.join(", ")
    );
    for v in versions().skip(1) {
        println!("cargo:rustc-check-cfg=cfg(egui_ge_0_{v})");
    }

    let enabled: Vec<u32> = versions()
        .filter(|v| std::env::var_os(format!("CARGO_FEATURE_EGUI_0_{v}")).is_some())
        .collect();
    // No feature: lib.rs stops with a clear error.
    let Some(&minor) = enabled.first() else {
        return;
    };
    if enabled.len() > 1 {
        println!(
            "cargo:warning=rust-ui: several egui versions enabled ({enabled:?}); using 0.{minor}. \
             Add `default-features = false` next to the `egui-0_NN` feature."
        );
    }
    println!("cargo:rustc-cfg=rust_ui_egui=\"{minor}\"");
    println!("cargo:rustc-cfg=rust_ui_egui_selected");
    for v in versions().skip(1).filter(|&v| minor >= v) {
        println!("cargo:rustc-cfg=egui_ge_0_{v}");
    }
}
