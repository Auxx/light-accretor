#pragma once

#include <QtCore/QString>
#include <QtQml/QQmlApplicationEngine>

// Selects the Qt Quick Controls style. Must run before the QML engine loads.
// (Setting QT_QUICK_CONTROLS_STYLE from Rust doesn't reach Qt on Windows: Qt
// reads the C runtime's copy of the environment.)
void preview_set_quick_style(const QString& name);

// True if `engine` has created a root object, i.e. its last load() worked.
bool preview_engine_loaded(const QQmlApplicationEngine& engine);
