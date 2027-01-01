// Starts the Qt application of the window. What Rust cannot ask of cxx-qt-lib is here: a
// QApplication, which the KDE style of the controls needs, and the style itself.
#pragma once

#include <QtCore/QString>

// Shows the window of the application whose desktop entry and icon are named appId, on the page named ("details", "history", "settings", "about"; anything else is the overview),
// and runs until it is closed. Gives the exit code: 1 when the interface could not be loaded
// (Kirigami missing, for example).
int runWindow(const QString &appId, const QString &displayName, const QString &version, const QString &page);

// Keeps the token of a click where Qt looks for it when a window asks to come forward: on Wayland the
// desktop lets it with one, and otherwise only marks it in the list of the windows.
void useActivationToken(const QString &token);
