#include "app.h"

#include <QApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QTimer>
#include <QUrl>

int runWindow(const QString &appId, const QString &displayName, const QString &version, const QString &page)
{
    // Plasma names its style in the environment. Elsewhere ask for the same one, so that the
    // window looks the same on every desktop that has it; Qt's own style stands in when it has not.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        QQuickStyle::setStyle(QStringLiteral("org.kde.desktop"));
        QQuickStyle::setFallbackStyle(QStringLiteral("Fusion"));
    }

    static int argc = 1;
    static char name[] = "ups-gui";
    static char *argv[] = {name, nullptr};
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("ups-gui"));
    QApplication::setApplicationDisplayName(displayName);
    QApplication::setApplicationVersion(version);
    // The desktop entry gives the window its icon and its name in the task manager.
    QApplication::setDesktopFileName(appId);
    QApplication::setWindowIcon(QIcon::fromTheme(appId, QIcon::fromTheme(QStringLiteral("battery"))));

    QQmlApplicationEngine engine;
    engine.setInitialProperties({{QStringLiteral("startPage"), page}});
    engine.load(QUrl(QStringLiteral("qrc:/qt/qml/upsgui/qml/Main.qml")));
    if (engine.rootObjects().isEmpty()) {
        return 1;
    }

    // For the screenshots of the documentation, and to check a change with no one at the
    // screen: with UPS_GUI_SCREENSHOT set to a file, the window saves a picture of itself there
    // once the first reading is shown, and closes. UPS_GUI_SCREENSHOT_HEIGHT makes the window
    // that many pixels tall, to show a long page whole.
    const QString picture = qEnvironmentVariable("UPS_GUI_SCREENSHOT");
    if (auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst()); window && !picture.isEmpty()) {
        if (const int height = qEnvironmentVariableIntValue("UPS_GUI_SCREENSHOT_HEIGHT"); height > 0) {
            window->setHeight(height);
        }
        QTimer::singleShot(3000, window, [window, picture]() {
            window->grabWindow().save(picture);
            QCoreApplication::quit();
        });
    }
    return QApplication::exec();
}

void useActivationToken(const QString &token)
{
    qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
}
