#include "helpers.h"

#include <QtQuickControls2/QQuickStyle>

void preview_set_quick_style(const QString& name)
{
    QQuickStyle::setStyle(name);
}

bool preview_engine_loaded(const QQmlApplicationEngine& engine)
{
    return !engine.rootObjects().isEmpty();
}
