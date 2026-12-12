fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main.slint", config).expect("slint build failed");
    embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional().unwrap();
}
