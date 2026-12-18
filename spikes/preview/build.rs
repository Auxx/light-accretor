use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("org.lightaccretor.preview").qml_files(["qml/Main.qml"]))
        .qt_module("Quick")
        .qt_module("QuickControls2")
        .files(["src/bridge.rs"])
        .include_dir("cpp")
        .cpp_file("cpp/helpers.cpp")
        .build();
    println!("cargo::rerun-if-changed=qml");
    println!("cargo::rerun-if-changed=cpp");
}
