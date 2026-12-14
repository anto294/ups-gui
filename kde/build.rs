//! Builds the Qt side of the window: the QObject of src/window.rs, the QML of qml/ as the module
//! "upsgui", and the few lines of C++ that start a Qt application (cpp/app.cpp).

use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("upsgui").qml_file("qml/Main.qml"))
        // Widgets: the KDE style of the controls draws them with the widget style, which
        // only a QApplication has.
        .qt_module("Widgets")
        .qt_module("Quick")
        .qt_module("QuickControls2")
        .include_dir("cpp")
        .cpp_file("cpp/app.cpp")
        .files(["src/window.rs"])
        .build();
}
