//! Turns the selected `eframe-0-XX` feature into cfgs used by `src/egui/compat.rs`:
//! `rt_egui` (some version selected) and `egui_ge_NN` (version >= 0.NN).

fn main() {
    const VERSIONS: std::ops::RangeInclusive<u32> = 29..=38;
    for v in VERSIONS {
        println!("cargo::rustc-check-cfg=cfg(egui_ge_{v})");
    }
    println!("cargo::rustc-check-cfg=cfg(rt_egui)");
    let selected: Vec<u32> =
        VERSIONS.filter(|v| std::env::var_os(format!("CARGO_FEATURE_EFRAME_0_{v}")).is_some()).collect();
    match selected.as_slice() {
        [] => {}
        [v] => {
            println!("cargo::rustc-cfg=rt_egui");
            for g in 29..=*v {
                println!("cargo::rustc-cfg=egui_ge_{g}");
            }
        }
        many => {
            let list: Vec<String> = many.iter().map(|v| format!("eframe-0-{v}")).collect();
            panic!(
                "rust-testing: enable only one eframe feature, got {}. Use `default-features = false` \
                 and the one that matches your eframe version.",
                list.join(", ")
            );
        }
    }
}
