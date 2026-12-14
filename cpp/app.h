// Starts the Qt application of the window. What Rust cannot ask of cxx-qt-lib is here: a
// QApplication, which the KDE style of the controls needs, and the style itself.
#pragma once

#include <QtCore/QString>

// Shows the window, on the page named ("details", "settings", "about"; anything else is the overview),
// and runs until it is closed. Gives the exit code: 1 when the interface could not be loaded
// (Kirigami missing, for example).
int runWindow(const QString &displayName, const QString &version, const QString &page);
