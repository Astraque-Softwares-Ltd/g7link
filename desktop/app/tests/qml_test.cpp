// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the desktop app's QML component tests (tests/qml/tst_*.qml) for
// qml_test.sh: Qt Quick Test with the app's bundled fonts loaded, as the app
// loads them, and `shotDir` set to the folder in G7LINK_QML_SHOTS ("" when
// unset), where a test that takes pictures saves them.
#include <QtCore/QDir>
#include <QtCore/QObject>
#include <QtGui/QFontDatabase>
#include <QtQml/QQmlContext>
#include <QtQml/QQmlEngine>
#include <QtQuickTest/quicktest.h>

class Setup : public QObject
{
    Q_OBJECT

public slots:
    void applicationAvailable()
    {
        const QDir dir(QStringLiteral(":/fonts"));
        for (const QString &name : dir.entryList({QStringLiteral("*.ttf")}, QDir::Files))
            QFontDatabase::addApplicationFont(dir.filePath(name));
    }

    void qmlEngineAvailable(QQmlEngine *engine)
    {
        engine->rootContext()->setContextProperty(QStringLiteral("shotDir"),
                                                  qEnvironmentVariable("G7LINK_QML_SHOTS"));
    }
};

QUICK_TEST_MAIN_WITH_SETUP(g7link, Setup)

#include "qml_test.moc"
