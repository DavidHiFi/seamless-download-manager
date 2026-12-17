fn main() {
    slint_build::compile_with_config(
        "ui/app.slint",
        // Debug builds name their elements, so the window tests can find rows.
        slint_build::CompilerConfiguration::new()
            .with_style("fluent-dark".into())
            .with_debug_info(std::env::var("PROFILE").is_ok_and(|p| p == "debug")),
    )
    .expect("the window layout failed to compile");
    embed_resource::compile("assets/sdm.rc", embed_resource::NONE).manifest_required().expect("icon resource");
}
