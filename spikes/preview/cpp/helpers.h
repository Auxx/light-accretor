#pragma once

#include <QtCore/QString>
#include <QtQml/QQmlApplicationEngine>
#include <QtQuick/QQuickItem>

#include <cstddef>
#include <cstdint>

// The native window ID (HWND on Windows) of `item`'s top-level window, or 0.
std::uint64_t preview_window_id(QQuickItem* item);

// Wayland (Linux, Task 2): the application's wl_display, through the QPA
// native interface; 0 elsewhere or when not on Wayland.
std::size_t preview_wl_display();

// Wayland: the wl_surface of `item`'s top-level window, or 0 (no window, not
// shown yet, or not on Wayland).
std::size_t preview_wl_surface(QQuickItem* item);

// The device pixel ratio of `item`'s top-level window (1.5 at 150 %; on
// Wayland it can differ from its screen's), or 1 without a window.
double preview_window_dpr(QQuickItem* item);

// The offset of `item`'s window's content in its native surface: the frame
// margins of decorations Qt draws itself (0 when the compositor draws them).
void preview_window_frame(QQuickItem* item, std::int32_t& left, std::int32_t& top);

// Asks `item`'s window to render (and so commit its surface) soon.
void preview_window_update(QQuickItem* item);

// Resizes `item`'s window to `width` × `height` logical pixels (a testing aid:
// a scripted live resize).
void preview_window_resize(QQuickItem* item, std::int32_t width, std::int32_t height);

// Closes `item`'s window as the user would (a testing aid: the shutdown order).
void preview_window_close(QQuickItem* item);

// Opens the popup named `name` (an objectName) in `item`'s window; false if
// there is none (a testing aid: a menu over the native surfaces).
bool preview_open_popup(QQuickItem* item, const QString& name);

// Selects the Qt Quick Controls style. Must run before the QML engine loads.
// (Setting QT_QUICK_CONTROLS_STYLE from Rust doesn't reach Qt on Windows: Qt
// reads the C runtime's copy of the environment.)
void preview_set_quick_style(const QString& name);

// True if `engine` has created a root object, i.e. its last load() worked.
bool preview_engine_loaded(const QQmlApplicationEngine& engine);
