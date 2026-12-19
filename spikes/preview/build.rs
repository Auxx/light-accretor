use std::path::PathBuf;
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    let mut builder =
        CxxQtBuilder::new_qml_module(QmlModule::new("org.lightaccretor.preview").qml_files(["qml/Main.qml"]))
            .qt_module("Quick")
            .qt_module("QuickControls2")
            .files(["src/bridge.rs"])
            .include_dir("cpp")
            .cpp_file("cpp/helpers.cpp");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // Wayland (Task 2): the helpers reach the wl_display and the window's
        // wl_surface through the QPA native interface, a private header.
        let qpa = qt_gui_qpa_include();
        // SAFETY: only adds an include directory.
        builder = unsafe {
            builder.cc_builder(move |cc| {
                cc.include(&qpa);
            })
        };
    }
    builder.build();
    println!("cargo::rerun-if-changed=qml");
    println!("cargo::rerun-if-changed=cpp");
}

/// The include directory of QtGui's QPA headers, from `qmake6 -query`:
/// `<QT_INSTALL_HEADERS>/QtGui/<QT_VERSION>`, which holds
/// `QtGui/qpa/qplatformnativeinterface.h` (as in Kinoteka's build.rs). Its
/// calls are virtual, so the binary takes no private Qt symbol.
fn qt_gui_qpa_include() -> PathBuf {
    let qmake = std::env::var("QMAKE").unwrap_or_else(|_| "qmake6".into());
    let query = |key: &str| {
        let out = Command::new(&qmake)
            .args(["-query", key])
            .output()
            .expect("qmake6 not found");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let dir = PathBuf::from(query("QT_INSTALL_HEADERS"))
        .join("QtGui")
        .join(query("QT_VERSION"));
    let header = dir.join("QtGui/qpa/qplatformnativeinterface.h");
    assert!(
        header.exists(),
        "{} not found; install qt6-qtbase-private-devel (Qt's QPA headers)",
        header.display()
    );
    dir
}
