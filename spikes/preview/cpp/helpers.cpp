#include "helpers.h"

#include <QtQuick/QQuickWindow>
#include <QtQuickControls2/QQuickStyle>

#ifdef __linux__
#include <QtGui/QGuiApplication>
#include <QtGui/qpa/qplatformnativeinterface.h>
#endif

std::uint64_t preview_window_id(QQuickItem* item)
{
    if (!item || !item->window())
        return 0;
    return static_cast<std::uint64_t>(item->window()->winId());
}

// Through the QPA native interface rather than QWaylandApplication, which Qt
// hands out only to a binary built against the same revision of it (as in
// Kinoteka). The call is virtual: no private Qt symbol is linked.
std::size_t preview_wl_display()
{
#ifdef __linux__
    auto* native = QGuiApplication::platformNativeInterface();
    if (!native || QGuiApplication::platformName() != QLatin1String("wayland"))
        return 0;
    return reinterpret_cast<std::size_t>(native->nativeResourceForIntegration("wl_display"));
#else
    return 0;
#endif
}

std::size_t preview_wl_surface(QQuickItem* item)
{
#ifdef __linux__
    if (!item || !item->window() || !item->window()->handle())
        return 0;
    auto* native = QGuiApplication::platformNativeInterface();
    if (!native || QGuiApplication::platformName() != QLatin1String("wayland"))
        return 0;
    return reinterpret_cast<std::size_t>(native->nativeResourceForWindow("surface", item->window()));
#else
    (void)item;
    return 0;
#endif
}

double preview_window_dpr(QQuickItem* item)
{
    if (!item || !item->window())
        return 1.0;
    return item->window()->devicePixelRatio();
}

void preview_window_frame(QQuickItem* item, std::int32_t& left, std::int32_t& top)
{
    left = 0;
    top = 0;
    if (!item || !item->window())
        return;
    const QMargins m = item->window()->frameMargins();
    left = m.left();
    top = m.top();
}

void preview_window_update(QQuickItem* item)
{
    if (item && item->window())
        item->window()->update();
}

void preview_window_resize(QQuickItem* item, std::int32_t width, std::int32_t height)
{
    if (item && item->window())
        item->window()->resize(width, height);
}

void preview_window_close(QQuickItem* item)
{
    if (item && item->window())
        item->window()->close();
}

bool preview_open_popup(QQuickItem* item, const QString& name)
{
    if (!item)
        return false;
    QObject* popup = item->findChild<QObject*>(name);
    if (!popup && item->window())
        popup = item->window()->findChild<QObject*>(name);
    if (!popup)
        return false;
    // As a right-click in the middle of the area does: the menu's parent, the
    // anchor item, moves there, then Menu.popup(parent, 0, 0).
    auto* anchor = popup->property("parent").value<QQuickItem*>();
    if (anchor && anchor->parentItem()) {
        anchor->setPosition({anchor->parentItem()->width() / 2, anchor->parentItem()->height() / 2});
        if (QMetaObject::invokeMethod(popup, "popup", Q_ARG(QQuickItem*, anchor), Q_ARG(qreal, 0), Q_ARG(qreal, 0),
                                      Q_ARG(QQuickItem*, nullptr)))
            return true;
    }
    return QMetaObject::invokeMethod(popup, "open");
}

void preview_set_quick_style(const QString& name)
{
    QQuickStyle::setStyle(name);
}

bool preview_engine_loaded(const QQmlApplicationEngine& engine)
{
    return !engine.rootObjects().isEmpty();
}
