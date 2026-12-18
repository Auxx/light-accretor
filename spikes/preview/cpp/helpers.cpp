#include "helpers.h"

#include <QtQuick/QQuickWindow>
#include <QtQuickControls2/QQuickStyle>

std::uint64_t preview_window_id(QQuickItem* item)
{
    if (!item || !item->window())
        return 0;
    return static_cast<std::uint64_t>(item->window()->winId());
}

void preview_set_quick_style(const QString& name)
{
    QQuickStyle::setStyle(name);
}

bool preview_engine_loaded(const QQmlApplicationEngine& engine)
{
    return !engine.rootObjects().isEmpty();
}
