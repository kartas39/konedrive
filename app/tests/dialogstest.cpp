#include "fakedaemon.h"
#include "notifier.h"
#include "qmlregistration.h"
#include "transfermodel.h"
#include "windowsection.h"

#include <KLocalizedQmlContext>
#include <KLocalizedString>

#include <QDateTime>
#include <QDesktopServices>
#include <QFile>
#include <QLocale>
#include <QQmlApplicationEngine>
#include <QElapsedTimer>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QRegularExpression>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>

/// Drops the release check's notification: it never asks GitHub here, and what is tested is
/// the window.
class DroppedNotices : public NotificationSink
{
public:
    void send(const Notice &) override { }
};

/// The app's objects and its window: Main.qml loaded as main() loads it.
struct App {
    Autostart autostart;
    DownloadProgressSettings progress;
    PlacesSettings places;
    TraySettings trayIcons;
    DaemonController daemon;
    AccountsModel accounts{&daemon};
    CurrentAccount current{&accounts};
    ServiceUnit serviceUnit;
    DroppedNotices releaseNotices;
    ReleaseCheck releaseCheck{QStringLiteral(KONEDRIVE_VERSION), &releaseNotices};
    QQmlApplicationEngine engine;
    QQuickWindow *window = nullptr;

    /// Loads and shows the window; false when it could not be loaded.
    bool load()
    {
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        window = engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        if (window) {
            window->show();
        }
        return window != nullptr;
    }

    template<typename T = QQuickItem>
    T *find(const char *name) const
    {
        return window->findChild<T *>(QLatin1String(name));
    }

    /// What is called `name` on the page called `page`: for what two pages have.
    template<typename T = QQuickItem>
    T *findOn(const char *page, const char *name) const
    {
        auto *found = window->findChild<QObject *>(QLatin1String(page));
        return found ? found->findChild<T *>(QLatin1String(name)) : nullptr;
    }

    /// Whether the sidebar shows the entry of the page `name`; the entries are a
    /// Repeater's, found by the visual tree.
    bool inSidebar(const QString &name) const
    {
        const QQuickItem *entry = named(window->contentItem(), QStringLiteral("sidebar-") + name);
        return entry && entry->isVisible();
    }

    static const QQuickItem *named(const QQuickItem *root, const QString &name)
    {
        const auto children = root->childItems();
        for (const QQuickItem *item : children) {
            if (item->objectName() == name) {
                return item;
            }
            if (const QQuickItem *found = named(item, name)) {
                return found;
            }
        }
        return nullptr;
    }

    /// The page the window shows: its objectName.
    QString pageShown() const
    {
        auto *stack = window->property("pageStack").value<QObject *>();
        auto *page = stack ? stack->property("currentItem").value<QObject *>() : nullptr;
        return page ? page->objectName() : QString();
    }
};

/// The window's pages, by what the account and its folder are, and its confirmations,
/// which act on the account they were opened for: another account chosen while one is
/// open — by a notification, the tray, or konedrivectl removing the one shown — closes it
/// and never redirects it. Main.qml as the app loads it, offscreen, against the fake daemon;
/// XDG_CONFIG_HOME is a temporary directory, and an address the window opens is kept here
/// rather than given to a browser.
class DialogsTest : public QObject
{
    Q_OBJECT

public Q_SLOTS:
    /// QDesktopServices' handler of https: what Qt.openUrlExternally was given.
    void openUrl(const QUrl &url)
    {
        m_opened << url;
    }

private:
    QTemporaryDir m_config;
    QList<QUrl> m_opened;

    static bool shown(const QObject *dialog)
    {
        return dialog->property("visible").toBool();
    }

    /// The visible form rows under `root`, by the visual tree, whose text holds `part`. A row is
    /// an ItemDelegate, as every FormCard delegate is; the items inside a row (its layout, its
    /// background) are parts of it, not rows, whatever Kirigami Addons names them.
    static int itemsSaying(const QQuickItem *root, const QString &part)
    {
        int n = 0;
        const auto children = root->childItems();
        for (const QQuickItem *item : children) {
            if (!item->isVisible()) {
                continue;
            }
            if (item->inherits("QQuickItemDelegate")) {
                if (item->property("text").toString().contains(part)) {
                    ++n;
                }
                continue;
            }
            n += itemsSaying(item, part);
        }
        return n;
    }

    /// The visible items of any kind under `root`, by the visual tree, whose text holds `part`.
    static int textsSaying(const QQuickItem *root, const QString &part)
    {
        int n = 0;
        const auto children = root->childItems();
        for (const QQuickItem *item : children) {
            if (!item->isVisible()) {
                continue;
            }
            if (item->property("text").toString().contains(part)) {
                ++n;
            }
            n += textsSaying(item, part);
        }
        return n;
    }

    /// The first visible item of any kind under `root`, by the visual tree, whose text is
    /// `text`; null when none is.
    static QQuickItem *itemWithText(QQuickItem *root, const QString &text)
    {
        const auto children = root->childItems();
        for (QQuickItem *item : children) {
            if (!item->isVisible()) {
                continue;
            }
            if (item->property("text").toString() == text) {
                return item;
            }
            if (QQuickItem *found = itemWithText(item, text)) {
                return found;
            }
        }
        return nullptr;
    }

    /// Two frames drawn since: what changed is laid out where it goes.
    static void waitForFrames(QQuickWindow *window)
    {
        QSignalSpy frames(window, &QQuickWindow::frameSwapped);
        QTRY_VERIFY((window->update(), frames.count() >= 2));
    }

    /// The first visible form row (delegate) under `root`, by the visual tree,
    /// whose description holds `part`; null when none does.
    static QQuickItem *itemDescribed(const QQuickItem *root, const QString &part)
    {
        const auto children = root->childItems();
        for (QQuickItem *item : children) {
            if (!item->isVisible()) {
                continue;
            }
            if (QLatin1String(item->metaObject()->className()).contains(QLatin1String("Delegate"))
                && item->property("description").toString().contains(part)) {
                return item;
            }
            if (QQuickItem *found = itemDescribed(item, part)) {
                return found;
            }
        }
        return nullptr;
    }

    /// The delegates a ListView has built: its content item's children
    /// named `name` (pooled ones included).
    static int builtRows(const QQuickItem *list, const QString &name)
    {
        const auto *content = list->property("contentItem").value<QQuickItem *>();
        int n = 0;
        const auto children = content ? content->childItems() : QList<QQuickItem *>();
        for (const QQuickItem *item : children) {
            n += item->objectName() == name;
        }
        return n;
    }

    /// The digits of `text`, so a count reads the same with or without its thousands apart.
    static QString digits(QString text)
    {
        return text.remove(QRegularExpression(QStringLiteral("[^0-9]")));
    }

private Q_SLOTS:
    void initTestCase()
    {
        QVERIFY(m_config.isValid());
        qputenv("XDG_CONFIG_HOME", QFile::encodeName(m_config.path()));
        KLocalizedString::setApplicationDomain("konedrive");
        QQuickStyle::setStyle(QStringLiteral("org.kde.desktop"));
        QDesktopServices::setUrlHandler(QStringLiteral("https"), this, "openUrl");
    }

    void init()
    {
        m_opened.clear();
    }

    /// Adding the first OneDrive: Sign In, its wait with the link to copy and Cancel, and why
    /// a sign-in added nothing. Added, its Status says it has no folder yet, the dialog that
    /// picks one opens for it, and the folder picked is registered once: nothing the window
    /// hears afterwards forgets or registers it again. One more is added from the switcher,
    /// which opens the browser at once; Cancel then leads back to Status.
    void addingAOneDrive()
    {
        QTemporaryDir home;
        QVERIFY(home.isValid());
        FakeDaemon fake({});
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_VERIFY(app.daemon.serviceAvailable());
        QTRY_COMPARE(app.pageShown(), QStringLiteral("signInPage"));
        auto *intro = app.find("addIntro");
        auto *signIn = app.find("signInButton");
        auto *wait = app.find("signInWait");
        auto *copy = app.find("copySignInLink");
        auto *error = app.find("addError");
        auto *picker = app.find<QObject>("folderPicker");
        QVERIFY(intro && signIn && wait && copy && error && picker);
        QVERIFY(intro->isVisible() && signIn->isVisible() && !wait->isVisible() && !error->isVisible());
        // With no account, only adding one and Settings are in the sidebar.
        QVERIFY(app.inSidebar(QStringLiteral("signIn")));
        QVERIFY(!app.inSidebar(QStringLiteral("status")));
        QVERIFY(!app.inSidebar(QStringLiteral("issues")));
        QVERIFY(app.inSidebar(QStringLiteral("settings")));

        // Refused: why, and Sign In again.
        fake.manager->refuseSignIn = QStringLiteral("no client id");
        QMetaObject::invokeMethod(signIn, "clicked");
        QTRY_VERIFY(error->isVisible());
        QCOMPARE(error->property("text").toString(), QStringLiteral("no client id"));
        QVERIFY(signIn->isVisible());

        // The sign-in waits in the browser: its link can be copied.
        fake.manager->refuseSignIn.clear();
        QMetaObject::invokeMethod(signIn, "clicked");
        QTRY_VERIFY(wait->isVisible());
        QVERIFY(!error->isVisible() && !signIn->isVisible() && !intro->isVisible());
        QTRY_COMPARE(m_opened.size(), 1);
        QVERIFY(copy->isEnabled());
        fake.finishSignIn(QStringLiteral("signed-in"), QStringLiteral("ann@example.com"));
        QTRY_COMPARE(app.accounts.count(), 1);
        QTRY_COMPARE(app.pageShown(), QStringLiteral("statusPage"));
        QCOMPARE(app.current.path(), fake.object(0)->path);
        QTRY_COMPARE(picker->property("item").value<QObject *>(), app.accounts.at(0));
        QTRY_VERIFY(app.find("headCard")->isVisible());
        QCOMPARE(app.find("headline")->property("text").toString(), QStringLiteral("No OneDrive folder yet"));
        QVERIFY(app.find("chooseFolderButton")->isVisible());
        QVERIFY(!app.find("stoppedFolderCard")->isVisible());
        QVERIFY(!app.inSidebar(QStringLiteral("signIn")));
        QVERIFY(app.inSidebar(QStringLiteral("status")));
        // Disconnecting it is in OneDrive Settings; Issues waits for a folder.
        QVERIFY(app.inSidebar(QStringLiteral("oneDriveSettings")));
        QVERIFY(!app.inSidebar(QStringLiteral("issues")));
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("issues")));
        QCOMPARE(app.pageShown(), QStringLiteral("statusPage"));

        // The folder picked: registered once, and only once whatever the window hears next.
        const QString folder = home.path() + QStringLiteral("/OneDrive");
        QMetaObject::invokeMethod(picker, "pick", Q_ARG(QVariant, QUrl::fromLocalFile(folder)));
        QTRY_VERIFY(fake.object(0)->sync->calls.contains(QStringLiteral("Register:") + folder));
        QVERIFY(QFileInfo(folder).isDir());
        fake.object(0)->sync->folder->decide("syncing", "listing");
        QTRY_VERIFY(app.inSidebar(QStringLiteral("issues")));
        fake.object(0)->account->set({{QStringLiteral("Mode"), QStringLiteral("read-only")}, {QStringLiteral("Label"), QStringLiteral("Ann")}});
        app.current.select(fake.object(0)->path);
        fake.object(0)->sync->folder->decide("ok", "up-to-date");
        QTest::qWait(200);
        const QStringList &calls = fake.object(0)->sync->calls;
        QCOMPARE(calls.count(QStringLiteral("Register:") + folder), 1);
        QVERIFY(!calls.contains(QStringLiteral("Unregister")));

        // One more, from the switcher: the browser at once, and Cancel leads back to Status.
        auto *switcher = app.find<QObject>("accountSwitcher");
        QVERIFY(switcher);
        QMetaObject::invokeMethod(switcher, "addRequested");
        QTRY_COMPARE(app.pageShown(), QStringLiteral("signInPage"));
        QTRY_VERIFY(wait->isVisible());
        QVERIFY(!signIn->isVisible() && !intro->isVisible());
        QTRY_COMPARE(m_opened.size(), 2);
        QMetaObject::invokeMethod(app.find("cancelSignIn"), "clicked");
        QTRY_COMPARE(app.pageShown(), QStringLiteral("statusPage"));
        QCOMPARE(app.accounts.count(), 1);
        fake.stop();
    }

    /// The folder picked for an account with no folder is checked first: one that is not
    /// empty, or another account's, is not registered; Status says why, and the dialog opens
    /// again. Choose Folder… opens it for the account shown. HOME is a temporary directory.
    void theFolderPickedIsChecked()
    {
        QTemporaryDir home;
        QVERIFY(home.isValid());
        const QByteArray realHome = qgetenv("HOME");
        qputenv("HOME", QFile::encodeName(home.path()));
        const QString family = home.path() + QStringLiteral("/OneDrive");
        FakeDaemon fake({QStringLiteral("ann@example.com"), QStringLiteral("Family")});
        fake.object(0)->account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}, {QStringLiteral("Email"), QStringLiteral("ann@example.com")}});
        fake.object(0)->sync->folder->decide("offline", "no-folder");
        fake.object(1)->account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.object(1)->sync->folder->set({{QStringLiteral("Path"), family}, {QStringLiteral("State"), QStringLiteral("ready")}, {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 2);
        app.current.select(fake.object(0)->path);
        QTRY_VERIFY(app.accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        QTRY_COMPARE(app.accounts.at(1)->sync()->rootPath(), family);
        auto *choose = app.find("chooseFolderButton");
        auto *refusal = app.find("folderRefusal");
        auto *picker = app.find<QObject>("folderPicker");
        QVERIFY(choose && refusal && picker);
        QTRY_VERIFY(choose->isVisible());
        QVERIFY(!refusal->isVisible());
        QMetaObject::invokeMethod(choose, "clicked");
        QCOMPARE(picker->property("item").value<QObject *>(), app.accounts.at(0));

        // Not empty: refused, said, and the dialog again.
        const QString full = home.path() + QStringLiteral("/Documents");
        QVERIFY(QDir().mkdir(full));
        QFile file(full + QStringLiteral("/notes.txt"));
        QVERIFY(file.open(QIODevice::WriteOnly));
        file.close();
        QMetaObject::invokeMethod(picker, "pick", Q_ARG(QVariant, QUrl::fromLocalFile(full)));
        const QString notEmpty = QStringLiteral("~/Documents is not an empty folder. Choose an empty folder for your OneDrive.");
        QTRY_VERIFY(refusal->isVisible());
        QCOMPARE(refusal->property("text").toString(), notEmpty);
        QCOMPARE(picker->property("title").toString(), notEmpty);
        QCOMPARE(picker->property("item").value<QObject *>(), app.accounts.at(0));

        // Family's folder: refused.
        QMetaObject::invokeMethod(picker, "pick", Q_ARG(QVariant, QUrl::fromLocalFile(family)));
        QTRY_COMPARE(refusal->property("text").toString(), QStringLiteral("~/OneDrive is already the folder of another OneDrive. Choose another folder."));
        QTest::qWait(100);
        QVERIFY(!fake.object(0)->sync->calls.join(QLatin1Char(' ')).contains(QStringLiteral("Register")));

        // An empty one: registered, and the refusal goes.
        const QString folder = home.path() + QStringLiteral("/OneDrive-ann");
        QMetaObject::invokeMethod(picker, "pick", Q_ARG(QVariant, QUrl::fromLocalFile(folder)));
        QTRY_VERIFY(fake.object(0)->sync->calls.contains(QStringLiteral("Register:") + folder));
        QVERIFY(!refusal->isVisible());
        fake.object(0)->sync->folder->decide("ok", "up-to-date");
        QTRY_VERIFY(!choose->isVisible());
        fake.stop();
        qputenv("HOME", realHome);
    }

    void aDialogStaysWithItsAccount()
    {
        FakeDaemon fake({QStringLiteral("Personal"), QStringLiteral("Family")});
        for (FakeAccountObject *object : std::as_const(fake.objects)) {
            object->account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
            object->sync->folder->set({{QStringLiteral("Path"), QString(QStringLiteral("/home/u/") + object->account->label())},
                                       {QStringLiteral("State"), QStringLiteral("ready")},
                                       {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        }
        QVERIFY(fake.start());
        // Paths, not the fake's objects: a removed account's object is deleted.
        const QString personal = fake.object(0)->path;
        const QString family = fake.object(1)->path;
        FakeSync *personalSync = fake.object(0)->sync;
        FakeSync *familySync = fake.object(1)->sync;

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 2);
        QTRY_VERIFY(accounts.at(1)->sync()->serviceAvailable());

        // Free Up Space asked for Family; a notification about Personal chooses it.
        current.select(family);
        QObject *freeUp = window->findChild<QObject *>(QStringLiteral("freeUpDialog"));
        QVERIFY(freeUp);
        QMetaObject::invokeMethod(freeUp, "open");
        QTRY_VERIFY(shown(freeUp));
        current.select(personal);
        QTRY_VERIFY(!shown(freeUp));
        // Confirmed all the same, it frees up the folder it asked about.
        QMetaObject::invokeMethod(freeUp, "confirm");
        QTRY_VERIFY(familySync->calls.contains(QStringLiteral("FreeUpSpace")));
        QVERIFY(!personalSync->calls.contains(QStringLiteral("FreeUpSpace")));

        // Remove, likewise.
        current.select(family);
        QObject *remove = window->findChild<QObject *>(QStringLiteral("removeDialog"));
        QVERIFY(remove);
        QMetaObject::invokeMethod(remove, "open");
        QTRY_VERIFY(shown(remove));
        QCOMPARE(remove->property("title").toString(), QStringLiteral("Disconnect Family?"));
        current.select(personal);
        QTRY_VERIFY(!shown(remove));
        QMetaObject::invokeMethod(remove, "confirm");
        QTRY_VERIFY(fake.manager->calls.contains(QStringLiteral("Remove:") + family));
        QVERIFY(!fake.manager->calls.contains(QStringLiteral("Remove:") + personal));
        QTRY_COMPARE(accounts.count(), 1);

        // The last account removed elsewhere while its Remove is open: the
        // dialog closes, and has nothing left to remove.
        QMetaObject::invokeMethod(remove, "open");
        QTRY_VERIFY(shown(remove));
        QCOMPARE(remove->property("title").toString(), QStringLiteral("Disconnect Personal?"));
        fake.removeAccount(personal);
        QTRY_VERIFY(!shown(remove));
        QTRY_COMPARE(remove->property("item").value<QObject *>(), nullptr);
        QMetaObject::invokeMethod(remove, "confirm");
        QTest::qWait(100);
        QVERIFY(!fake.manager->calls.contains(QStringLiteral("Remove:") + personal));

        fake.stop();
    }

    /// How the folder syncs, on OneDrive Settings: the two-way switch follows Mode. Turned on,
    /// it asks the daemon at once; turned off while changes are unsent, it shows the switch that
    /// waits, with its two ways out, and stays off.
    void theTwoWaySwitch()
    {
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        // The whole window is loaded here, and it opens a sign-in address in the
        // browser: the fake refuses the switch before any sign-in starts.
        fake.account->readWriteFails = QStringLiteral("cannot listen on localhost");
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 1);
        QTRY_VERIFY(app.accounts.at(0)->sync()->serviceAvailable() && app.accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("oneDriveSettings")));
        auto *twoWay = app.findOn<QQuickItem>("oneDriveSettingsPage", "twoWaySwitch");
        auto *line = app.findOn<QQuickItem>("oneDriveSettingsPage", "modeSwitchLine");
        auto *now = app.findOn<QQuickItem>("oneDriveSettingsPage", "switchToReadOnlyNow");
        auto *keep = app.findOn<QQuickItem>("oneDriveSettingsPage", "cancelReadOnlySwitch");
        auto *accountError = app.findOn<QQuickItem>("oneDriveSettingsPage", "accountError");
        QVERIFY(twoWay && line && now && keep && accountError);
        QTRY_VERIFY(twoWay->isVisible() && twoWay->isEnabled());
        QVERIFY(!twoWay->property("checked").toBool());
        QVERIFY(!line->isVisible());
        const auto toggle = [twoWay](bool on) {
            twoWay->setProperty("checked", on);
            QMetaObject::invokeMethod(twoWay, "toggled");
        };

        // Turned on: asked at once. The fake refuses it, so no browser opens, and it stays off.
        toggle(true);
        QTRY_VERIFY(app.accounts.at(0)->account()->switchingTo().isEmpty() && app.accounts.at(0)->account()->actionError().length() > 0);
        QVERIFY(fake.account->calls.contains(QStringLiteral("SetMode:read-write:no-force")));
        QCOMPARE(app.accounts.at(0)->account()->actionError(), QStringLiteral("Two-way sync was not turned on: cannot listen on localhost"));
        QTRY_VERIFY(!twoWay->property("checked").toBool());

        // It follows the mode the account runs in.
        fake.account->set({{QStringLiteral("Mode"), QStringLiteral("read-write")}});
        QTRY_VERIFY(twoWay->property("checked").toBool());

        // Turned off with nothing unsent: switched at once.
        toggle(false);
        QTRY_VERIFY(fake.account->calls.contains(QStringLiteral("SetMode:read-only:no-force")));
        QTRY_COMPARE(app.accounts.at(0)->account()->mode(), QStringLiteral("read-only"));
        QTRY_VERIFY(app.accounts.at(0)->account()->switchingTo().isEmpty());
        QVERIFY(!twoWay->property("checked").toBool());
        QVERIFY(!line->isVisible() && !now->isVisible());

        // Turned off while changes are unsent: off, and the line says that the switch waits.
        fake.account->set({{QStringLiteral("Mode"), QStringLiteral("read-write")}});
        QTRY_VERIFY(twoWay->property("checked").toBool());
        fake.account->unsentChanges = 2;
        toggle(false);
        QTRY_COMPARE(line->property("text").toString(),
                     QStringLiteral("Switching to read-only: 2 changes still to send. The folder turns read-only by itself once they are uploaded."));
        QVERIFY(!twoWay->property("checked").toBool() && !twoWay->isEnabled());
        QVERIFY(now->isVisible() && keep->isVisible());
        QTRY_VERIFY(app.accounts.at(0)->account()->switchingTo().isEmpty());
        QVERIFY(!accountError->isVisible());

        // Keep Two-Way Sync takes the wish back: on, and the line is gone.
        fake.account->calls.clear();
        QTRY_VERIFY(keep->isEnabled());
        QMetaObject::invokeMethod(keep, "clicked");
        QTRY_VERIFY(fake.account->calls.contains(QStringLiteral("SetMode:read-write:no-force")));
        QTRY_VERIFY(twoWay->property("checked").toBool() && twoWay->isEnabled());
        QTRY_VERIFY(!line->isVisible());

        // Switch Now forces it.
        toggle(false);
        QTRY_VERIFY(now->isVisible());
        QTRY_VERIFY(now->isEnabled());
        QMetaObject::invokeMethod(now, "clicked");
        QTRY_VERIFY(fake.account->calls.contains(QStringLiteral("SetMode:read-only:force")));
        QTRY_COMPARE(app.accounts.at(0)->account()->mode(), QStringLiteral("read-only"));
        QTRY_VERIFY(!line->isVisible());
        QVERIFY(!twoWay->property("checked").toBool());

        // Turned on, it waits for the browser: on while it does, with its link and Cancel,
        // and off again once cancelled.
        fake.account->readWriteFails.clear();
        auto *cancel = app.findOn<QQuickItem>("oneDriveSettingsPage", "cancelTwoWayButton");
        QVERIFY(cancel);
        toggle(true);
        QTRY_VERIFY(app.accounts.at(0)->account()->modeSignInPending());
        QTRY_COMPARE(line->property("text").toString(), QStringLiteral("Waiting for you to allow KOneDrive to change your files in your browser…"));
        QVERIFY(twoWay->property("checked").toBool() && !twoWay->isEnabled());
        QVERIFY(cancel->isVisible());
        QMetaObject::invokeMethod(cancel, "clicked");
        QTRY_VERIFY(!line->isVisible());
        QVERIFY(!twoWay->property("checked").toBool() && twoWay->isEnabled());

        fake.stop();
    }

    /// Disconnecting and moving to another folder are never refused for what is unsent:
    /// the question says first how many changes stay on this device only. Another folder,
    /// confirmed, forgets this one, and Status has Choose Folder… for the new one.
    void disconnectingAndAnotherFolderWarnOfUnsentChanges()
    {
        FakeDaemon fake;
        const QString root = QStringLiteral("/home/u/OneDrive");
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root}, {QStringLiteral("State"), QStringLiteral("ready")}, {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->sync()->rootPath() == root);
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("oneDriveSettings")));
        QObject *remove = window->findChild<QObject *>(QStringLiteral("removeDialog"));
        auto *page = window->findChild<QObject *>(QStringLiteral("oneDriveSettingsPage"));
        QObject *another = page ? page->findChild<QObject *>(QStringLiteral("anotherFolderDialog")) : nullptr;
        QVERIFY(remove && another);

        // Nothing unsent: the question says only what disconnecting does.
        const QString stops = QStringLiteral("KOneDrive stops syncing ") + root;
        QMetaObject::invokeMethod(remove, "open");
        QTRY_VERIFY(shown(remove));
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("UnsentCount")));
        QTest::qWait(100);
        QVERIFY(remove->property("subtitle").toString().startsWith(stops));
        QMetaObject::invokeMethod(remove, "close");
        QTRY_VERIFY(!shown(remove));

        // Two changes unsent: said first, in both questions.
        const QString warning = QStringLiteral("2 changes made here are not uploaded yet: they stay on this device only, as plain files.");
        fake.sync->uploadQueueRows = {{1, QStringLiteral("update"), root + QStringLiteral("/a.odt"), QStringLiteral("pending"), 0, 10, QString(), 0},
                                 {2, QStringLiteral("create"), root + QStringLiteral("/b.odt"), QStringLiteral("pending"), 0, 10, QString(), 0}};
        QMetaObject::invokeMethod(remove, "open");
        QTRY_VERIFY(shown(remove));
        QTRY_VERIFY(remove->property("subtitle").toString().startsWith(warning));
        QVERIFY(remove->property("subtitle").toString().contains(stops));
        QMetaObject::invokeMethod(remove, "close");
        QTRY_VERIFY(!shown(remove));
        QVERIFY(!fake.manager->calls.join(QLatin1Char(' ')).contains(QStringLiteral("Remove")));

        QMetaObject::invokeMethod(another, "open");
        QTRY_VERIFY(shown(another));
        QTRY_VERIFY(another->property("subtitle").toString().startsWith(warning));
        QVERIFY(another->property("subtitle").toString().contains(stops));
        // Declined: nothing is forgotten.
        QMetaObject::invokeMethod(another, "close");
        QTRY_VERIFY(!shown(another));
        QTest::qWait(100);
        QVERIFY(!fake.sync->calls.contains(QStringLiteral("Unregister")));
        // Asked again and confirmed: forgotten, and Status has Choose Folder….
        QMetaObject::invokeMethod(another, "open");
        QTRY_VERIFY(shown(another));
        QMetaObject::invokeMethod(another, "confirm");
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("Unregister")));
        QTRY_VERIFY(!shown(another));
        QTRY_VERIFY(accounts.at(0)->sync()->rootPath().isEmpty());
        fake.sync->folder->decide("offline", "no-folder");
        auto *choose = window->findChild<QQuickItem *>(QStringLiteral("chooseFolderButton"));
        QVERIFY(choose);
        QTRY_VERIFY(choose->isVisible());

        fake.stop();
    }

    /// Issue #80: OneDrive Settings' previews switch shows what the daemon says and sets
    /// it; the line about Dolphin's previews shows while it is off. The free space to keep
    /// is changed only after Edit.
    void theThumbnailsSetting()
    {
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        // The whole window is loaded here, and it opens a sign-in address in the
        // browser: the fake refuses the switch before any sign-in starts.
        fake.account->readWriteFails = QStringLiteral("cannot listen on localhost");
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("oneDriveSettings")));
        auto *thumbnails = window->findChild<QQuickItem *>(QStringLiteral("thumbnailsSwitch"));
        auto *offLine = window->findChild<QQuickItem *>(QStringLiteral("thumbnailsOffLine"));
        QVERIFY(thumbnails && offLine);
        QTRY_VERIFY(thumbnails->isVisible());
        QVERIFY(thumbnails->property("checked").toBool());
        QVERIFY(!offLine->isVisible());

        // A switch turned by the user asks the daemon; the daemon's answer is what shows.
        thumbnails->setProperty("checked", false);
        QMetaObject::invokeMethod(thumbnails, "toggled");
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("SetThumbnails:off")));
        QTRY_VERIFY(!thumbnails->property("checked").toBool());
        QTRY_VERIFY(offLine->isVisible());

        // Changed elsewhere (konedrivectl), the page follows.
        fake.sync->folder->set({{QStringLiteral("Thumbnails"), true}});
        QTRY_VERIFY(thumbnails->property("checked").toBool());
        QTRY_VERIFY(!offLine->isVisible());

        // Issue #217: the free space to keep, in gigabytes, shows what the daemon says
        // and is set through it. Its box takes no input, and so no wheel, until Edit, which
        // turns into Save: Save sends the number, also one typed and not yet taken by the
        // box, Enter is Save, and the same number sends nothing.
        auto *reserveBox = window->findChild<QQuickItem *>(QStringLiteral("freeSpaceReserveBox"));
        auto *edit = window->findChild<QQuickItem *>(QStringLiteral("editFreeSpaceReserveButton"));
        QVERIFY(reserveBox && edit);
        QTRY_COMPARE(reserveBox->property("value").toInt(), 10);
        QVERIFY(!reserveBox->isEnabled());
        QCOMPARE(edit->property("text").toString(), QStringLiteral("Edit"));
        const auto sent = [&fake] {
            return fake.sync->calls.filter(QStringLiteral("SetFreeSpaceReserve:"));
        };

        auto *row = window->findChild<QObject *>(QStringLiteral("freeSpaceReserveRow"));
        QVERIFY(row);
        QMetaObject::invokeMethod(edit, "clicked");
        QVERIFY(reserveBox->isEnabled());
        QCOMPARE(edit->property("text").toString(), QStringLiteral("Save"));
        reserveBox->setProperty("value", 25);
        QMetaObject::invokeMethod(edit, "clicked");
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("SetFreeSpaceReserve:25")));
        QVERIFY(!reserveBox->isEnabled());
        QCOMPARE(edit->property("text").toString(), QStringLiteral("Edit"));
        QTRY_COMPARE(row->property("kept").toInt(), 25);
        QTRY_COMPARE(reserveBox->property("value").toInt(), 25);

        // Typed over what Edit selects, and Enter: not yet taken by the box, still sent.
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));
        QMetaObject::invokeMethod(edit, "clicked");
        QTest::keyClick(window, '4');
        QTest::keyClick(window, '0');
        QTest::keyClick(window, Qt::Key_Return);
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("SetFreeSpaceReserve:40")));
        QVERIFY(!reserveBox->isEnabled());
        QTRY_COMPARE(row->property("kept").toInt(), 40);
        QTRY_COMPARE(reserveBox->property("value").toInt(), 40);

        const qsizetype before = sent().size();
        QMetaObject::invokeMethod(edit, "clicked");
        QMetaObject::invokeMethod(edit, "clicked");
        QVERIFY(!reserveBox->isEnabled());

        // Changed elsewhere (konedrivectl), the page follows and sends nothing back.
        fake.sync->folder->set({{QStringLiteral("FreeSpaceReserve"), qulonglong(3)}});
        QTRY_COMPARE(reserveBox->property("value").toInt(), 3);
        QCOMPARE(sent().size(), before);
        fake.stop();
    }

    /// Issue #95: pausing on metered connections and on battery is the whole app's, on the
    /// Settings page; the controls show what the manager says and set it there, and the
    /// wheel does not turn the choice for battery.
    void theHoldSettings()
    {
        FakeDaemon fake;
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_VERIFY(daemon.serviceAvailable());
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("settings")));
        QQuickItem *metered = nullptr;
        QQuickItem *battery = nullptr;
        QTRY_VERIFY((metered = window->findChild<QQuickItem *>(QStringLiteral("meteredSwitch"))));
        QTRY_VERIFY((battery = window->findChild<QQuickItem *>(QStringLiteral("batteryCombo"))));
        QTRY_VERIFY(metered->isVisible() && metered->isEnabled());
        QVERIFY(metered->property("checked").toBool());
        QCOMPARE(battery->property("currentIndex").toInt(), 1);
        // Scrolling the page over it does not change the setting.
        QVERIFY(!battery->property("wheelEnabled").toBool());

        // Turned by the user, the manager is asked; its answer is what shows.
        metered->setProperty("checked", false);
        QMetaObject::invokeMethod(metered, "toggled");
        QTRY_VERIFY(fake.manager->calls.contains(QStringLiteral("SetPauseOnMetered:off")));
        QTRY_VERIFY(!metered->property("checked").toBool());
        QMetaObject::invokeMethod(battery, "activated", Q_ARG(int, 2));
        QTRY_VERIFY(fake.manager->calls.contains(QStringLiteral("SetOnBattery:pause")));
        QTRY_COMPARE(battery->property("currentIndex").toInt(), 2);

        // Changed elsewhere (konedrivectl settings), the page follows.
        fake.manager->set({{QStringLiteral("PauseOnMetered"), true}, {QStringLiteral("OnBattery"), QStringLiteral("sync")}});
        QTRY_VERIFY(metered->property("checked").toBool());
        QTRY_COMPARE(battery->property("currentIndex").toInt(), 0);

        // With the daemon gone, the controls cannot be used.
        fake.stop();
        QTRY_VERIFY(!daemon.serviceAvailable());
        QTRY_VERIFY(!metered->isEnabled());
        QVERIFY(!battery->isEnabled());
    }

    /// The foot of the sidebar names this build's version on every page, and leads to
    /// KOneDrive's releases on GitHub; a daemon of another build (installed, not restarted) adds
    /// a line, which goes once the daemon runs this build; while a newer release is out, the link
    /// says so, until it is not newer or the check is turned off in Settings.
    void theVersionLine()
    {
        FakeDaemon fake;
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_VERIFY(daemon.serviceAvailable());

        QQuickItem *line = nullptr;
        QQuickItem *service = nullptr;
        QTRY_VERIFY((line = window->findChild<QQuickItem *>(QStringLiteral("versionLine"))));
        QTRY_VERIFY((service = window->findChild<QQuickItem *>(QStringLiteral("serviceVersionLine"))));
        const QString commit = QStringLiteral(KONEDRIVE_COMMIT);
        QCOMPARE(line->property("text").toString(), QStringLiteral("Version %1").arg(QStringLiteral(KONEDRIVE_VERSION)));
        QVERIFY(line->isVisible());
        // The same build: no second line.
        QVERIFY(!service->isVisible());

        // Another build comes up (installed, not restarted before).
        fake.stop();
        QTRY_VERIFY(!daemon.serviceAvailable());
        QVERIFY(!service->isVisible());
        fake.manager->setBuild(QStringLiteral("0.0.9-dev.55"), QStringLiteral("1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b"));
        QVERIFY(fake.start());
        QTRY_VERIFY(service->isVisible());
        QCOMPARE(service->property("text").toString(),
                 QStringLiteral("Service: 0.0.9-dev.55 — restart it to use this version"));

        // The same version from another commit differs too.
        fake.stop();
        QTRY_VERIFY(!service->isVisible());
        fake.manager->setBuild(QStringLiteral(KONEDRIVE_VERSION), QStringLiteral("1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b"));
        QVERIFY(fake.start());
        QTRY_VERIFY(service->isVisible());

        // Restarted on this build: the line goes.
        fake.stop();
        QTRY_VERIFY(!daemon.serviceAvailable());
        fake.manager->setBuild(QStringLiteral(KONEDRIVE_VERSION), commit);
        QVERIFY(fake.start());
        QTRY_VERIFY(daemon.serviceAvailable());
        QVERIFY(!service->isVisible());
        QCOMPARE(line->property("text").toString(), QStringLiteral("Version %1").arg(QStringLiteral(KONEDRIVE_VERSION)));

        // KOneDrive's releases; a newer one is out, then this build is the latest.
        const QString releases = QStringLiteral("https://github.com/kartas39/konedrive/releases");
        auto *release = window->findChild<QQuickItem *>(QStringLiteral("releaseLine"));
        QVERIFY(release);
        QVERIFY(release->isVisible());
        QCOMPARE(release->property("text").toString(), QStringLiteral("KOneDrive on GitHub"));
        QCOMPARE(release->property("url").toString(), releases);
        QCOMPARE(release->property("horizontalAlignment").toInt(), int(Qt::AlignLeft));
        const QByteArray newer = QByteArrayLiteral("{\"tag_name\": \"v99.0.0\", \"html_url\": \"https://github.com/kartas39/konedrive/releases/tag/v99.0.0\"}");
        QVERIFY(releaseCheck.takeAnswer(newer));
        QTRY_COMPARE(release->property("text").toString(), QStringLiteral("New version available: 99.0.0"));
        QCOMPARE(release->property("url").toString(), releases);
        QVERIFY(releaseCheck.takeAnswer(QByteArrayLiteral("{\"tag_name\": \"v0.0.1\", \"html_url\": \"https://github.com/kartas39/konedrive/releases/tag/v0.0.1\"}")));
        QTRY_COMPARE(release->property("text").toString(), QStringLiteral("KOneDrive on GitHub"));

        // Turned off in Settings: the newer release is no longer said; the link stays.
        QVERIFY(releaseCheck.takeAnswer(newer));
        QTRY_COMPARE(release->property("text").toString(), QStringLiteral("New version available: 99.0.0"));
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("settings")));
        QQuickItem *check = nullptr;
        QTRY_VERIFY((check = window->findChild<QQuickItem *>(QStringLiteral("checkForNewVersions"))));
        QTRY_VERIFY(check->isVisible());
        QVERIFY(check->property("checked").toBool());
        check->setProperty("checked", false);
        QMetaObject::invokeMethod(check, "toggled");
        QVERIFY(!releaseCheck.enabled());
        QTRY_COMPARE(release->property("text").toString(), QStringLiteral("KOneDrive on GitHub"));
        QVERIFY(release->isVisible());
        releaseCheck.setEnabled(true);
    }

    /// Issue #57: while the account holds back by itself, the head of Status says why,
    /// with a Sync Anyway button; Resume, in the page's header, is for a pause of the user's.
    void theStatusShowsAHold()
    {
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")},
                                {QStringLiteral("HeldBack"), QStringLiteral("metered")}});
        fake.sync->folder->decide("paused", "held-back");
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        auto *headline = window->findChild<QQuickItem *>(QStringLiteral("headline"));
        auto *anyway = window->findChild<QQuickItem *>(QStringLiteral("syncAnywayButton"));
        auto *resume = window->findChild<QObject *>(QStringLiteral("resumeAction"));
        QVERIFY(headline && anyway && resume);
        QTRY_COMPARE(headline->property("text").toString(), QStringLiteral("Paused: metered connection"));
        QVERIFY(anyway->isVisible());
        QVERIFY(!resume->property("visible").toBool());

        fake.sync->folder->set({{QStringLiteral("HeldBack"), QStringLiteral("power-saver")}});
        QTRY_COMPARE(headline->property("text").toString(), QStringLiteral("Paused: power-saver mode"));
        QMetaObject::invokeMethod(anyway, "clicked");
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("SyncAnyway")));
        fake.sync->folder->decide("ok", "up-to-date", {{QStringLiteral("HeldBack"), QString()}});
        QTRY_COMPARE(headline->property("text").toString(), QStringLiteral("Up to date"));
        QVERIFY(!anyway->isVisible());
        fake.stop();
    }

    /// What Issues lists that needs the user is one line on Status while there is any, and
    /// it leads there.
    void theStatusLeadsToIssues()
    {
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        auto *headline = window->findChild<QQuickItem *>(QStringLiteral("headline"));
        auto *line = window->findChild<QQuickItem *>(QStringLiteral("issuesLine"));
        QVERIFY(headline && line);
        QTRY_VERIFY(headline->isVisible());
        QVERIFY(!line->isVisible());

        fake.sync->conflicts->set({{QStringLiteral("Count"), QVariant::fromValue<uint>(2)}});
        QTRY_VERIFY(line->isVisible());
        QCOMPARE(line->property("text").toString(), QStringLiteral("Kept both versions of 2 files"));
        QMetaObject::invokeMethod(line, "clicked");
        QTRY_COMPARE(window->property("currentPage").toString(), QStringLiteral("issues"));
        fake.sync->conflicts->set({{QStringLiteral("Count"), QVariant::fromValue<uint>(0)}});
        QTRY_VERIFY(!line->isVisible());
        fake.stop();
    }

    /// A folder that stopped (moved, deleted, its disk gone) leaves the account with no
    /// working folder: Status says why it stopped, with Try Again, and how many changes made
    /// here stay in it. Sync Now, Pause and Open Folder have nothing to do then, and OneDrive
    /// Settings leaves another folder to Status. Use Another Folder… opens the dialog that
    /// picks one; the folder picked is registered once the one that stopped is forgotten: here
    /// the same path, gone now.
    void aStoppedFolderIsGivenAnotherOnStatus()
    {
        QTemporaryDir home;
        QVERIFY(home.isValid());
        const QByteArray realHome = qgetenv("HOME");
        qputenv("HOME", QFile::encodeName(home.path()));
        const QString root = home.path() + QStringLiteral("/OneDrive");
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root}, {QStringLiteral("State"), QStringLiteral("ready")}, {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        fake.sync->folder->decide("ok", "up-to-date");
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 1);
        QTRY_COMPARE(app.accounts.at(0)->sync()->rootPath(), root);
        auto *syncNow = app.find<QObject>("syncNowAction");
        auto *pause = app.find<QObject>("pauseAction");
        auto *open = app.find<QObject>("openFolderAction");
        auto *step = app.find("stoppedFolderCard");
        auto *stoppedLine = app.find("stoppedLine");
        auto *unsentLine = app.find("unsentLine");
        auto *tryAgain = app.find("tryAgainButton");
        auto *another = app.find("useAnotherFolderButton");
        auto *picker = app.find<QObject>("folderPicker");
        QVERIFY(syncNow && pause && open && step && stoppedLine && unsentLine && tryAgain && another && picker);
        QTRY_VERIFY(shown(syncNow) && shown(pause) && shown(open));
        QVERIFY(!step->isVisible());

        // Stopped, with two changes made here not uploaded.
        const QString trouble = QStringLiteral("the sync folder is not at ") + root + QStringLiteral(" any more");
        fake.sync->uploadQueueRows = {{1, QStringLiteral("update"), root + QStringLiteral("/a.odt"), QStringLiteral("pending"), 0, 10, QString(), 0},
                                      {2, QStringLiteral("create"), root + QStringLiteral("/b.odt"), QStringLiteral("pending"), 0, 10, QString(), 0}};
        fake.sync->folder->decide("warning", "stopped", {{QStringLiteral("State"), QStringLiteral("error")}, {QStringLiteral("Trouble"), trouble}});
        QTRY_VERIFY(step->isVisible());
        QVERIFY(!shown(syncNow) && !shown(pause) && !shown(open));
        QVERIFY(!app.find("headCard")->isVisible());
        QVERIFY(stoppedLine->isVisible());
        QCOMPARE(stoppedLine->property("description").toString(), trouble);
        QTRY_VERIFY(unsentLine->isVisible());
        QVERIFY(unsentLine->property("text").toString().startsWith(QStringLiteral("2 changes made here are not uploaded yet")));
        QMetaObject::invokeMethod(tryAgain, "clicked");
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("Refresh")));
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("oneDriveSettings")));
        QTRY_COMPARE(app.pageShown(), QStringLiteral("oneDriveSettingsPage"));
        QVERIFY(!app.findOn("oneDriveSettingsPage", "anotherFolderButton")->isVisible());
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        QTRY_VERIFY(step->isVisible());

        // Use Another Folder…: the folder that stopped forgotten first, then the one picked registered.
        QVERIFY(!fake.sync->calls.contains(QStringLiteral("Unregister")));
        QMetaObject::invokeMethod(another, "clicked");
        QCOMPARE(picker->property("item").value<QObject *>(), app.accounts.at(0));
        QMetaObject::invokeMethod(picker, "pick", Q_ARG(QVariant, QUrl::fromLocalFile(root)));
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("Register:") + root));
        QVERIFY(fake.sync->calls.indexOf(QStringLiteral("Unregister")) >= 0);
        QVERIFY(fake.sync->calls.indexOf(QStringLiteral("Unregister")) < fake.sync->calls.indexOf(QStringLiteral("Register:") + root));
        QVERIFY(QFileInfo(root).isDir());
        fake.sync->folder->decide("ok", "up-to-date", {{QStringLiteral("State"), QStringLiteral("ready")}, {QStringLiteral("Trouble"), QString()}});
        QTRY_VERIFY(!step->isVisible());
        QTRY_VERIFY(shown(open));
        fake.stop();
        qputenv("HOME", realHome);
    }

    /// The head of Status says "Read-only for now" while a two-way folder cannot be watched
    /// (Folder.Writable); and while the check of the local files runs, since when and why,
    /// which goes once it ended. A read-only account has its Uploading card all the same.
    void theStatusShowsReadOnlyAndTheLocalScan()
    {
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}, {QStringLiteral("Mode"), QStringLiteral("read-write")}});
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        fake.sync->scan->set({{QStringLiteral("State"), QStringLiteral("running")},
                              {QStringLiteral("Reason"), QStringLiteral("start")},
                              {QStringLiteral("Started"), QVariant::fromValue<qlonglong>(QDateTime::currentSecsSinceEpoch() - 125)}});
        fake.sync->folder->decide("syncing", "transferring");
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        auto *detail = window->findChild<QQuickItem *>(QStringLiteral("headDetail"));
        QVERIFY(detail);
        QTRY_VERIFY(accounts.at(0)->account()->mode() == QLatin1String("read-write"));
        QTRY_VERIFY(!detail->property("text").toString().startsWith(QStringLiteral("Read-only")));
        fake.sync->folder->set({{QStringLiteral("Writable"), false}});
        QTRY_COMPARE(detail->property("text").toString(), QStringLiteral("Read-only for now"));
        fake.sync->folder->set({{QStringLiteral("Writable"), true}});
        QTRY_VERIFY(!detail->property("text").toString().startsWith(QStringLiteral("Read-only")));
        auto *line = window->findChild<QQuickItem *>(QStringLiteral("scanLine"));
        QVERIFY(line);
        QTRY_VERIFY(line->isVisible());
        QCOMPARE(line->property("text").toString(),
                 QStringLiteral("Checking local files — started 2 min ago, as syncing started"));

        // A check that ended says nothing: what changes after it is seen as it is made.
        fake.sync->scan->set({{QStringLiteral("State"), QStringLiteral("idle")},
                              {QStringLiteral("Finished"), QVariant::fromValue<qlonglong>(QDateTime::currentSecsSinceEpoch() - 300)},
                              {QStringLiteral("Took"), QVariant::fromValue<uint>(40)}});
        QTRY_VERIFY(!line->isVisible());

        fake.account->set({{QStringLiteral("Mode"), QStringLiteral("read-only")}});
        QTRY_VERIFY(accounts.at(0)->account()->mode() == QLatin1String("read-only"));
        auto *uploading = window->findChild<QQuickItem *>(QStringLiteral("uploadingCard"));
        QVERIFY(uploading);
        QVERIFY(uploading->isVisible());
        fake.stop();
    }

    /// Files starting and ending one after another move nothing on Status: History, under the
    /// files moving now, keeps its place while they are folded into their line, and opened with
    /// none, one or more than have a row each way, and as what is left to download empties and
    /// fills.
    void filesStartingAndEndingMoveNothingOnStatus()
    {
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}, {QStringLiteral("Mode"), QStringLiteral("read-write")}});
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        fake.sync->folder->decide("syncing", "transferring");
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->account()->state() == QLatin1String("signed-in"));
        SyncController *sync = accounts.at(0)->sync();
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        auto *status = window->findChild<QQuickItem *>(QStringLiteral("statusPage"));
        auto *list = window->findChild<QQuickItem *>(QStringLiteral("historyList"));
        auto *history = window->findChild<QQuickItem *>(QStringLiteral("historyCard"));
        QVERIFY(status && list && history);
        QTRY_VERIFY(history->isVisible());

        // Where History begins, once what changed is laid out and drawn.
        const auto historyAt = [list] {
            return list->property("headerItem").value<QQuickItem *>()->property("historyY").toReal();
        };
        const auto file = [](const char *name) {
            return KonedriveTransfer{QStringLiteral("/home/u/OneDrive/") + QLatin1String(name), 10, 100};
        };
        waitForFrames(window);
        const qreal folded = historyAt();
        QVERIFY(folded > 0);
        auto *toggle = window->findChild<QQuickItem *>(QStringLiteral("movingNowToggle"));
        auto *downloadingNow = window->findChild<QQuickItem *>(QStringLiteral("downloadingNow"));
        QVERIFY(toggle && downloadingNow);
        QVERIFY(toggle->isVisible());
        QVERIFY(!downloadingNow->isVisible());
        QCOMPARE(toggle->property("description").toString(), QStringLiteral("Nothing moving"));

        // Folded: files come and go in its one line, and none of them shows.
        fake.sync->transfers->setDownloads({file("a.jpg"), file("b.jpg")});
        fake.sync->transfers->setUploads({file("x.odt")});
        QTRY_COMPARE(sync->transfers()->count(), 2);
        QTRY_COMPARE(sync->uploads()->count(), 1);
        waitForFrames(window);
        QCOMPARE(historyAt(), folded);
        QCOMPARE(toggle->property("description").toString(), QStringLiteral("2 downloading · 1 uploading"));
        QCOMPARE(textsSaying(status, QStringLiteral("a.jpg")), 0);
        fake.sync->transfers->setDownloads({});
        fake.sync->transfers->setUploads({});
        QTRY_COMPARE(sync->transfers()->count(), 0);
        QTRY_COMPARE(sync->uploads()->count(), 0);
        waitForFrames(window);
        QCOMPARE(historyAt(), folded);
        QCOMPARE(toggle->property("description").toString(), QStringLiteral("Nothing moving"));

        // Opened: each way's files, in a card as tall with none as with many.
        QMetaObject::invokeMethod(toggle, "clicked");
        QTRY_VERIFY(downloadingNow->isVisible());
        waitForFrames(window);
        const qreal at = historyAt();
        QVERIFY(at > folded);
        QCOMPARE(textsSaying(status, QStringLiteral("Nothing downloading now")), 1);
        QCOMPARE(textsSaying(status, QStringLiteral("Nothing uploading now")), 1);

        // One file down.
        fake.sync->transfers->setDownloads({file("a.jpg")});
        QTRY_COMPARE(sync->transfers()->count(), 1);
        waitForFrames(window);
        QCOMPARE(historyAt(), at);
        QCOMPARE(textsSaying(status, QStringLiteral("a.jpg")), 1);
        QCOMPARE(textsSaying(status, QStringLiteral("Nothing downloading now")), 0);

        // Five down, two up: the first three seen have the rows, the rest is one line.
        fake.sync->transfers->setDownloads({file("a.jpg"), file("b.jpg"), file("c.jpg"), file("d.jpg"), file("e.jpg")});
        fake.sync->transfers->setUploads({file("x.odt"), file("y.odt")});
        QTRY_COMPARE(sync->transfers()->count(), 5);
        QTRY_COMPARE(sync->uploads()->count(), 2);
        waitForFrames(window);
        QCOMPARE(historyAt(), at);
        QCOMPARE(textsSaying(status, QStringLiteral("c.jpg")), 1);
        QCOMPARE(textsSaying(status, QStringLiteral("d.jpg")), 0);
        QCOMPARE(textsSaying(status, QStringLiteral("and 2 more")), 1);
        QCOMPARE(textsSaying(status, QStringLiteral("y.odt")), 1);
        // Each in its place, none over another: the last row, the line under it, the
        // uploads' heading, and History under all of them.
        {
            const auto top = [](QQuickItem *item) { return item->mapToScene(QPointF(0, 0)).y(); };
            const auto bottom = [](QQuickItem *item) { return item->mapToScene(QPointF(0, item->height())).y(); };
            QQuickItem *lastRow = itemWithText(status, QStringLiteral("c.jpg"));
            QQuickItem *more = itemWithText(status, QStringLiteral("and 2 more"));
            QQuickItem *uploadsHeading = itemWithText(status, QStringLiteral("Uploading now"));
            QQuickItem *lastUpload = itemWithText(status, QStringLiteral("y.odt"));
            QVERIFY(lastRow && more && uploadsHeading && lastUpload);
            QVERIFY2(bottom(lastRow) <= top(more), qPrintable(QStringLiteral("%1 > %2").arg(bottom(lastRow)).arg(top(more))));
            QVERIFY2(bottom(more) <= top(uploadsHeading), qPrintable(QStringLiteral("%1 > %2").arg(bottom(more)).arg(top(uploadsHeading))));
            QVERIFY2(bottom(lastUpload) <= top(history), qPrintable(QStringLiteral("%1 > %2").arg(bottom(lastUpload)).arg(top(history))));
        }

        // The first one ends: the next one seen takes its row.
        fake.sync->transfers->setDownloads({file("b.jpg"), file("c.jpg"), file("d.jpg"), file("e.jpg")});
        QTRY_COMPARE(sync->transfers()->count(), 4);
        waitForFrames(window);
        QCOMPARE(historyAt(), at);
        QCOMPARE(textsSaying(status, QStringLiteral("a.jpg")), 0);
        QCOMPARE(textsSaying(status, QStringLiteral("d.jpg")), 1);
        QCOMPARE(textsSaying(status, QStringLiteral("and 1 more")), 1);

        // What is left to download fills and empties: its lines stay, and say so.
        fake.sync->transfers->set({{QStringLiteral("DownloadLeftCount"), QVariant::fromValue<uint>(7)},
                                   {QStringLiteral("DownloadLeftBytes"), QVariant::fromValue<qulonglong>(4096)}});
        QTRY_COMPARE(sync->downloadLeftCount(), 7u);
        waitForFrames(window);
        QCOMPARE(historyAt(), at);
        fake.sync->transfers->set({{QStringLiteral("DownloadLeftCount"), QVariant::fromValue<uint>(0)},
                                   {QStringLiteral("DownloadLeftBytes"), QVariant::fromValue<qulonglong>(0)}});
        QTRY_COMPARE(sync->downloadLeftCount(), 0u);
        waitForFrames(window);
        QCOMPARE(historyAt(), at);
        auto *left = window->findChild<QQuickItem *>(QStringLiteral("downloadingCardLeft"));
        QVERIFY(left && left->isVisible());
        QCOMPARE(left->property("text").toString(), QStringLiteral("0 files left"));

        // All of them end.
        fake.sync->transfers->setDownloads({});
        fake.sync->transfers->setUploads({});
        QTRY_COMPARE(sync->transfers()->count(), 0);
        QTRY_COMPARE(sync->uploads()->count(), 0);
        waitForFrames(window);
        QCOMPARE(historyAt(), at);
        QCOMPARE(textsSaying(status, QStringLiteral("Nothing downloading now")), 1);
        QCOMPARE(textsSaying(status, QStringLiteral("Nothing uploading now")), 1);

        // Folded again: the line alone.
        QMetaObject::invokeMethod(toggle, "clicked");
        QTRY_VERIFY(!downloadingNow->isVisible());
        waitForFrames(window);
        QCOMPARE(historyAt(), folded);
        fake.stop();
    }

    /// With no service, Status says so and starts it; a start refused (the test bus
    /// has no systemd) says it could not, and offers to start again.
    void theStatusStartsTheService()
    {
        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        auto *card = window->findChild<QQuickItem *>(QStringLiteral("serviceCard"));
        auto *start = window->findChild<QQuickItem *>(QStringLiteral("startServiceButton"));
        QVERIFY(card && start);
        QTRY_VERIFY(card->isVisible());
        QCOMPARE(start->property("text").toString(), QStringLiteral("Start Service"));
        QMetaObject::invokeMethod(start, "clicked");
        QTRY_VERIFY(!serviceUnit.startError().isEmpty());
        QTRY_COMPARE(start->property("text").toString(), QStringLiteral("Start Again"));
        QVERIFY(card->isVisible());
    }

    /// Status's History is folded until it is opened: then it lists the events the daemon
    /// keeps, newest first. What is typed in its search keeps the events whose path holds it,
    /// in any case, and a search nothing matches says so.
    void theHistorySearchKeepsWhatMatches()
    {
        const QString root = QStringLiteral("/home/u/OneDrive");
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        fake.sync->log = {{3, QStringLiteral("uploaded"), root + QStringLiteral("/Docs/report.odt"), QString()},
                          {2, QStringLiteral("downloaded"), root + QStringLiteral("/Photos/beach.jpg"), QString()},
                          {1, QStringLiteral("downloaded"), root + QStringLiteral("/docs/budget.ods"), QString()}};
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 1);
        QTRY_COMPARE(app.accounts.at(0)->sync()->activity()->count(), 3);
        QTRY_COMPARE(app.pageShown(), QStringLiteral("statusPage"));
        auto *list = app.find("historyList");
        auto *toggle = app.find("historyToggle");
        auto *search = app.find("historySearch");
        auto *nothingFound = app.find("nothingFound");
        QVERIFY(list && toggle && search && nothingFound);
        QTRY_VERIFY(toggle->isVisible());
        QCOMPARE(toggle->property("description").toString(), QStringLiteral("3 events"));
        QCOMPARE(list->property("count").toInt(), 0);
        QVERIFY(!search->isVisible());

        QMetaObject::invokeMethod(toggle, "clicked");
        QTRY_COMPARE(list->property("count").toInt(), 3);
        // Its rows in sight, under all that is above them: only those are built.
        QMetaObject::invokeMethod(list, "positionViewAtEnd");
        const auto nameAt = [list](int index) {
            QQuickItem *row = nullptr;
            QMetaObject::invokeMethod(list, "itemAtIndex", Q_RETURN_ARG(QQuickItem *, row), Q_ARG(int, index));
            return row ? row->property("name").toString() : QString();
        };
        QTRY_COMPARE(nameAt(0), QStringLiteral("report.odt"));
        QTRY_VERIFY(search->isVisible());
        QVERIFY(!nothingFound->isVisible());

        app.window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(app.window));
        search->forceActiveFocus();
        const auto type = [&app](const char *text) {
            for (const char *key = text; *key != '\0'; ++key) {
                QTest::keyClick(app.window, *key);
            }
        };
        type("DOCS");
        QTRY_COMPARE(list->property("count").toInt(), 2);
        QTRY_COMPARE(nameAt(0), QStringLiteral("report.odt"));
        QTRY_COMPARE(nameAt(1), QStringLiteral("budget.ods"));
        type("/none");
        QTRY_COMPARE(list->property("count").toInt(), 0);
        QTRY_VERIFY(nothingFound->isVisible());

        // Folded again: no rows.
        QMetaObject::invokeMethod(toggle, "clicked");
        QTRY_VERIFY(!search->isVisible());
        QVERIFY(!nothingFound->isVisible());
        fake.stop();
    }

    /// What Free Up did shows on Status until it is closed, with the account it was done
    /// for; closed, it is gone, also after another account was shown. Nothing freed says so.
    void theFreeUpResultStaysUntilClosed()
    {
        FakeDaemon fake({QStringLiteral("Personal"), QStringLiteral("Family")});
        for (FakeAccountObject *object : std::as_const(fake.objects)) {
            object->account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
            object->sync->folder->set({{QStringLiteral("Path"), QString(QStringLiteral("/home/u/") + object->account->label())},
                                       {QStringLiteral("State"), QStringLiteral("ready")},
                                       {QStringLiteral("Source"), QStringLiteral("onedrive")}});
            object->sync->folder->decide("ok", "up-to-date");
        }
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 2);
        const QString personal = fake.object(0)->path;
        app.current.select(personal);
        QTRY_VERIFY(app.accounts.at(0)->sync()->serviceAvailable());
        auto *message = app.find("freeUpMessage");
        auto *close = app.find<QObject>("closeFreeUpMessage");
        QVERIFY(message && close);
        QVERIFY(!message->isVisible());

        app.accounts.at(0)->sync()->freeUpSpace();
        QTRY_VERIFY(fake.object(0)->sync->calls.contains(QStringLiteral("FreeUpSpace")));
        QTRY_VERIFY(message->isVisible());
        QCOMPARE(message->property("text").toString(), QStringLiteral("Nothing was freed up."));
        app.current.select(fake.object(1)->path);
        QTRY_VERIFY(!message->isVisible());
        app.current.select(personal);
        QTRY_VERIFY(message->isVisible());

        QMetaObject::invokeMethod(close, "trigger");
        QTRY_VERIFY(!message->isVisible());
        app.current.select(fake.object(1)->path);
        app.current.select(personal);
        QTest::qWait(100);
        QVERIFY(!message->isVisible());
        fake.stop();
    }

    /// The space on Status: what is on this device, with what is always kept and its size,
    /// and Unpin All while anything is. Unpin All, confirmed, unpins the folder itself
    /// (Files.Unpin), which lets every pin in it go.
    void unpinAllUnpinsTheFolder()
    {
        const QString root = QStringLiteral("/home/u/OneDrive");
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")},
                                {QStringLiteral("LocalBytes"), QVariant::fromValue<qulonglong>(40ULL << 20)},
                                {QStringLiteral("PinnedCount"), QVariant::fromValue<uint>(3)},
                                {QStringLiteral("PinnedBytes"), QVariant::fromValue<qulonglong>(12ULL << 20)}});
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 1);
        QTRY_COMPARE(app.accounts.at(0)->sync()->pinnedCount(), 3U);
        auto *button = app.find("unpinAllButton");
        auto *dialog = app.find<QObject>("unpinAllDialog");
        auto *local = app.find("localBytesLine");
        QVERIFY(button && dialog && local);
        const QLocale locale;
        QTRY_VERIFY(button->isVisible());
        QCOMPARE(local->property("text").toString(),
                 locale.formattedDataSize(40ULL << 20) + QStringLiteral(" on this device · 3 items always kept (") + locale.formattedDataSize(12ULL << 20) + QLatin1Char(')'));

        QMetaObject::invokeMethod(dialog, "open");
        QTRY_VERIFY(shown(dialog));
        QVERIFY(dialog->property("subtitle").toString().startsWith(QStringLiteral("3 items (") + locale.formattedDataSize(12ULL << 20) + QStringLiteral(") are no longer")));
        QMetaObject::invokeMethod(dialog, "confirm");
        QTRY_VERIFY(fake.files->calls.contains(QStringLiteral("Unpin:") + root));
        QTRY_VERIFY(!shown(dialog));
        fake.sync->folder->set({{QStringLiteral("PinnedCount"), QVariant::fromValue<uint>(0)}, {QStringLiteral("PinnedBytes"), QVariant::fromValue<qulonglong>(0)}});
        QTRY_VERIFY(!button->isVisible());
        QCOMPARE(local->property("text").toString(), locale.formattedDataSize(40ULL << 20) + QStringLiteral(" on this device"));
        fake.stop();
    }

    /// A notification opens the window where it is dealt with (Notice::section): Status,
    /// Status with its History open, or on Issues its section at the top, wherever the list
    /// was left.
    void aNoticeOpensItsSection_data()
    {
        QTest::addColumn<int>("section");
        QTest::addColumn<QString>("page");
        /// On Issues, the row brought to the top; -1 for the top of the list, Can't Upload.
        QTest::addColumn<int>("topRow");
        QTest::newRow("status") << int(WindowSection::Status) << QStringLiteral("status") << 0;
        QTest::newRow("can't upload") << int(WindowSection::CantUpload) << QStringLiteral("issues") << -1;
        // Its heading, then the 30 conflicts.
        QTest::newRow("kept both versions") << int(WindowSection::KeptBothVersions) << QStringLiteral("issues") << 0;
        QTest::newRow("not in the folder") << int(WindowSection::NotInFolder) << QStringLiteral("issues") << 31;
        QTest::newRow("history") << int(WindowSection::History) << QStringLiteral("status") << 0;
    }

    void aNoticeOpensItsSection()
    {
        QFETCH(int, section);
        QFETCH(QString, page);
        QFETCH(int, topRow);
        const QString root = QStringLiteral("/home/u/OneDrive");
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")},
                                {QStringLiteral("SkippedCount"), QVariant::fromValue<qulonglong>(50)}});
        fake.sync->conflicts->set({{QStringLiteral("Count"), QVariant::fromValue<uint>(30)}});
        fake.sync->skippedList.clear();
        for (int i = 0; i < 50; ++i) {
            fake.sync->skippedList << KonedriveNotInFolderItem{root + QStringLiteral("/Shared/%1").arg(i), QStringLiteral("shared"), QString(), QString()};
        }
        for (int i = 0; i < 30; ++i) {
            fake.sync->conflictList << KonedriveConflict{i, root + QStringLiteral("/%1.txt").arg(i), root + QStringLiteral("/%1-fedora.txt").arg(i), QStringLiteral("copy")};
        }
        fake.sync->keptBack = {{QStringLiteral("one-action"), QStringLiteral("forbidden"), 2, 2048}};
        QVERIFY(fake.start());
        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 1);
        SyncController *sync = app.accounts.at(0)->sync();
        QTRY_VERIFY(sync->serviceAvailable() && sync->conflicts()->count() == 30);

        // Issues filled and left at its end; then Status.
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("issues")));
        auto *list = app.find("issuesList");
        QVERIFY(list);
        QTRY_COMPARE(list->property("count").toInt(), 1 + 30 + 1 + 50);
        QMetaObject::invokeMethod(list, "positionViewAtEnd");
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        QTRY_COMPARE(app.pageShown(), QStringLiteral("statusPage"));
        auto *status = app.find<QObject>("statusPage");
        QVERIFY(!status->property("historyShown").toBool());

        QMetaObject::invokeMethod(app.window, "showSection", Q_ARG(QVariant, sectionName(WindowSection(section))));
        QTRY_COMPARE(app.window->property("currentPage").toString(), page);
        QCOMPARE(status->property("historyShown").toBool(), WindowSection(section) == WindowSection::History);
        if (page == QLatin1String("issues")) {
            const auto top = [list] {
                int row = -1;
                QMetaObject::invokeMethod(list, "indexAt", Q_RETURN_ARG(int, row), Q_ARG(qreal, 0), Q_ARG(qreal, list->property("contentY").toReal() + 1));
                return row;
            };
            if (topRow < 0) {
                QTRY_COMPARE(list->property("contentY").toReal(), list->property("originY").toReal());
            } else {
                QTRY_COMPARE(top(), topRow);
            }
        }
        fake.stop();
    }

    void aRestoreHoldCanBeClearedFromIssuesAfterLocalDeletion()
    {
        FakeDaemon fake;
        fake.sync->folder->set({{QStringLiteral("Path"), QStringLiteral("/home/u/OneDrive")},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        QVERIFY(fake.start());

        App app;
        QVERIFY(app.load());
        QTRY_COMPARE(app.accounts.count(), 1);
        QTRY_VERIFY(app.accounts.at(0)->sync()->serviceAvailable());
        QMetaObject::invokeMethod(app.window, "showPage", Q_ARG(QVariant, QStringLiteral("issues")));
        QTRY_COMPARE(app.window->property("currentPage").toString(), QStringLiteral("issues"));
        auto *issues = app.find("issuesPage");
        QVERIFY(issues);
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("RestoreHolds")));
        auto *sync = app.accounts.at(0)->sync();
        const auto pending = sync->pendingCount();
        const auto blocked = sync->blockedCount();
        fake.sync->restoreHolds = {{QStringLiteral("saved-id"), QStringLiteral("/home/u/OneDrive/notes.txt"), true}};
        QTRY_COMPARE(app.accounts.at(0)->sync()->restoreHolds().size(), 1);
        QCOMPARE(sync->pendingCount(), pending);
        QCOMPARE(sync->blockedCount(), blocked);
        QTRY_VERIFY(itemDescribed(issues, QStringLiteral("Queued deletion from OneDrive")));
        QVERIFY(QMetaObject::invokeMethod(itemDescribed(issues, QStringLiteral("Queued deletion from OneDrive")), "clicked"));

        auto *dialog = app.find<QObject>("restoreHoldReviewDialog");
        QVERIFY(dialog);
        QTRY_VERIFY(dialog->property("visible").toBool());
        const auto details = dialog->property("details").toMap();
        QCOMPARE(details.value(QStringLiteral("path")).toString(), QStringLiteral("/home/u/OneDrive/notes.txt"));
        QVERIFY(details.value(QStringLiteral("removing")).toBool());
        QVERIFY(details.value(QStringLiteral("versions")).toStringList().constFirst().contains(QStringLiteral("Ada")));
        QVERIFY(QMetaObject::invokeMethod(dialog, "confirm"));
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("ClearRestoreHold:saved-id:cloud-revision:delete")));
        QTRY_VERIFY(app.accounts.at(0)->sync()->restoreHolds().isEmpty());
        fake.stop();
    }

    /// Issue #20: with 5000 changes OneDrive has no room for and 3 names it
    /// refuses, Issues and Status come up at once and build a handful of rows
    /// — a line per reason, files only for a per-file reason opened — and the
    /// window never asks for every row.
    void thousandsKeptBackAreAFewLines()
    {
        const QString root = QStringLiteral("/home/u/OneDrive");
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}, {QStringLiteral("Mode"), QStringLiteral("read-write")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")}});
        fake.sync->queue->set({{QStringLiteral("PendingCount"), QVariant::fromValue<uint>(2)},
                               {QStringLiteral("PendingBytes"), QVariant::fromValue<qulonglong>(1024)},
                               {QStringLiteral("BlockedCount"), QVariant::fromValue<uint>(5005)}});
        fake.sync->transfers->set({{QStringLiteral("DownloadLeftCount"), QVariant::fromValue<uint>(1234)},
                                   {QStringLiteral("DownloadLeftBytes"), QVariant::fromValue<qulonglong>(3ULL << 30)},
                                   {QStringLiteral("DownloadDoneBytes"), QVariant::fromValue<qulonglong>(1ULL << 30)},
                                   {QStringLiteral("DownloadTimeLeft"), QVariant::fromValue<uint>(720)},
                                   {QStringLiteral("UploadLeftCount"), QVariant::fromValue<uint>(2)},
                                   {QStringLiteral("UploadLeftBytes"), QVariant::fromValue<qulonglong>(1024)},
                                   {QStringLiteral("UploadDoneBytes"), QVariant::fromValue<qulonglong>(0)},
                                   {QStringLiteral("UploadTimeLeft"), QVariant::fromValue<uint>(0)}});
        fake.sync->keptBack = {{QStringLiteral("one-action"), QStringLiteral("quota-exceeded"), 5000, 5000ULL << 20},
                               {QStringLiteral("one-action"), QStringLiteral("forbidden"), 2, 2048},
                               {QStringLiteral("per-file"), QStringLiteral("name-characters"), 3, 30}};
        KonedriveSkippedList quota;
        for (int i = 0; i < 5000; ++i) {
            quota << KonedriveSkippedItem{root + QStringLiteral("/big/%1.bin").arg(i), QStringLiteral("quota-exceeded")};
        }
        fake.sync->keptBackFiles.insert(QStringLiteral("quota-exceeded"), quota);
        fake.sync->keptBackFiles.insert(QStringLiteral("name-characters"),
                                        {{root + QStringLiteral("/a:b"), QStringLiteral("name-characters")},
                                         {root + QStringLiteral("/c?d"), QStringLiteral("name-characters")},
                                         {root + QStringLiteral("/e|f"), QStringLiteral("name-characters")}});
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->sync()->blockedCount() == 5005);
        SyncController *sync = accounts.at(0)->sync();

        QElapsedTimer clock;
        clock.start();
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("issues")));
        auto *page = window->findChild<QQuickItem *>(QStringLiteral("issuesPage"));
        QVERIFY(page);
        QTRY_VERIFY(sync->notUploadedKnown());
        QTRY_COMPARE(itemsSaying(page, QStringLiteral("changes: OneDrive is full")), 1);
        QVERIFY2(clock.elapsed() < 3000, qPrintable(QString::number(clock.elapsed())));
        QCOMPARE(itemsSaying(page, QStringLiteral("3 files")), 1);
        QCOMPARE(itemsSaying(page, root), 0);
        QCOMPARE(itemsSaying(page, QStringLiteral("Check Again")), 2);
        QCOMPARE(itemsSaying(page, QStringLiteral("Open OneDrive on the Web")), 1);
        const int rows = itemsSaying(page, QString());
        QVERIFY2(rows <= 10, qPrintable(QString::number(rows)));

        // What OneDrive did not allow is checked again by a refresh; no sign-in is offered for it.
        QCOMPARE(itemsSaying(page, QStringLiteral("changes: OneDrive does not allow this change")), 1);
        QCOMPARE(itemsSaying(page, QStringLiteral("Sign In Again")), 0);
        QQuickItem *tryAgain = itemDescribed(page, QStringLiteral("If OneDrive allows these changes now, they go up."));
        QVERIFY(tryAgain);
        QCOMPARE(tryAgain->property("text").toString(), QStringLiteral("Check Again"));
        QVERIFY(!fake.sync->calls.contains(QStringLiteral("Refresh")));
        QMetaObject::invokeMethod(tryAgain, "clicked");
        QTRY_VERIFY(fake.sync->calls.contains(QStringLiteral("Refresh")));

        // Opened, the refused names are listed; the full OneDrive never is.
        QMetaObject::invokeMethod(page, "setOpened", Q_ARG(QVariant, QStringLiteral("name-characters")), Q_ARG(QVariant, true));
        auto *perFile = window->findChild<QQuickItem *>(QStringLiteral("perFileGroup"));
        QVERIFY(perFile);
        QTRY_COMPARE(itemsSaying(perFile, root), 3);
        QVERIFY(fake.sync->calls.contains(QStringLiteral("NotUploadedFiles:name-characters:20")));
        QVERIFY(!fake.sync->calls.join(QLatin1Char(' ')).contains(QStringLiteral("NotUploadedFiles:quota-exceeded")));

        // Status: what is left is in each way's card (issue #16), and one line leads to what can't upload.
        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("status")));
        auto *status = window->findChild<QQuickItem *>(QStringLiteral("statusPage"));
        QVERIFY(status);
        auto *link = window->findChild<QQuickItem *>(QStringLiteral("issuesLine"));
        QVERIFY(link);
        QTRY_VERIFY(link->isVisible());
        QVERIFY2(link->property("text").toString().contains(QStringLiteral("005 changes can't upload")), qPrintable(link->property("text").toString()));
        const auto left = [window](const char *name) {
            auto *item = window->findChild<QQuickItem *>(QLatin1String(name));
            return item && item->isVisible() ? item->property("text").toString() : QString();
        };
        // Sizes as the locale writes them, and 1234 with or without its thousands apart.
        const QLocale locale;
        const QString down = left("downloadingCardLeft");
        QVERIFY2(down.startsWith(QLatin1Char('1'))
                     && down.endsWith(QStringLiteral("234 files left · ") + locale.formattedDataSize(3ULL << 30) + QStringLiteral(" · about 12 min")),
                 qPrintable(down));
        QCOMPARE(left("uploadingCardLeft"), QStringLiteral("2 changes left · ") + locale.formattedDataSize(1024));
        QCOMPARE(itemsSaying(status, root + QLatin1Char('/')), 0);
        QVERIFY(itemsSaying(status, QString()) <= 20);

        // Nothing left to download: its line stays, and says so.
        fake.sync->transfers->set({{QStringLiteral("DownloadLeftCount"), QVariant::fromValue<uint>(0)}});
        QTRY_VERIFY(left("downloadingCardLeft").startsWith(QStringLiteral("0 files left")));
        QVERIFY(!left("uploadingCardLeft").isEmpty());

        QVERIFY(!fake.sync->calls.contains(QStringLiteral("Changes")));
        QVERIFY(!fake.sync->calls.contains(QStringLiteral("NotUploaded")));
        fake.stop();
    }

    /// Issue #39: 5 000 skipped entries and 5 000 conflicts are the first
    /// 200 of each in Issues' one list, which builds only the rows in sight,
    /// each followed by "and 4800 more"; a count that keeps moving asks for
    /// the skipped list again at most once a second.
    void thousandsSkippedAndConflictsAreAFewRows()
    {
        const QString root = QStringLiteral("/home/u/OneDrive");
        FakeDaemon fake;
        fake.account->set({{QStringLiteral("State"), QStringLiteral("signed-in")}});
        fake.sync->folder->set({{QStringLiteral("Path"), root},
                                {QStringLiteral("State"), QStringLiteral("ready")},
                                {QStringLiteral("Source"), QStringLiteral("onedrive")},
                                {QStringLiteral("SkippedCount"), QVariant::fromValue<qulonglong>(5000)}});
        fake.sync->conflicts->set({{QStringLiteral("Count"), QVariant::fromValue<uint>(5000)}});
        fake.sync->skippedList.clear();
        for (int i = 0; i < 5000; ++i) {
            fake.sync->skippedList << KonedriveNotInFolderItem{root + QStringLiteral("/Shared/%1").arg(i), QStringLiteral("shared"), QString(), QString()};
            fake.sync->conflictList << KonedriveConflict{i, root + QStringLiteral("/%1.txt").arg(i), root + QStringLiteral("/%1-fedora.txt").arg(i), QStringLiteral("copy")};
        }
        QVERIFY(fake.start());

        Autostart autostart;
        DownloadProgressSettings progress;
        PlacesSettings places;
        TraySettings trayIcons;
        DaemonController daemon;
        AccountsModel accounts(&daemon);
        CurrentAccount current(&accounts);
        ServiceUnit serviceUnit;
        DroppedNotices releaseNotices;
        ReleaseCheck releaseCheck(QStringLiteral(KONEDRIVE_VERSION), &releaseNotices);
        registerKonedriveQml(&daemon, &accounts, &current, &autostart, &progress, &places, &trayIcons, &serviceUnit, &releaseCheck);

        QQmlApplicationEngine engine;
        KLocalization::setupLocalizedContext(&engine);
        engine.loadFromModule("org.konedrive.app.window", "Main");
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        window->show();
        QTRY_COMPARE(accounts.count(), 1);
        QTRY_VERIFY(accounts.at(0)->sync()->serviceAvailable() && accounts.at(0)->sync()->skippedCount() == 5000);
        SyncController *sync = accounts.at(0)->sync();

        QMetaObject::invokeMethod(window, "showPage", Q_ARG(QVariant, QStringLiteral("issues")));
        auto *list = window->findChild<QQuickItem *>(QStringLiteral("issuesList"));
        QVERIFY(list);
        QTRY_COMPARE(sync->skipped().size(), 5000);
        QTRY_COMPARE(sync->conflicts()->count(), 200);
        // Each section: its heading, 200 rows and the line that counts the rest.
        QTRY_COMPARE(list->property("count").toInt(), 2 * (1 + 200 + 1));
        // Taller rows first: a few in sight, and a few more built beyond them.
        QTRY_VERIFY(builtRows(list, QStringLiteral("conflictRow")) >= 3);
        QTest::qWait(100);
        QVERIFY2(builtRows(list, QStringLiteral("conflictRow")) <= 20, "more rows built than a few screens hold");
        // After the conflicts, the line that counts the rest of them.
        QMetaObject::invokeMethod(list, "positionViewAtIndex", Q_ARG(int, 201), Q_ARG(int, 1));
        const auto shownRow = [list](const char *name) -> QQuickItem * {
            const auto *content = list->property("contentItem").value<QQuickItem *>();
            const auto children = content ? content->childItems() : QList<QQuickItem *>();
            for (QQuickItem *item : children) {
                if (item->objectName() == QLatin1String(name) && item->isVisible()) {
                    return item;
                }
            }
            return nullptr;
        };
        QTRY_VERIFY(shownRow("conflictsMore"));
        auto *conflictsMore = shownRow("conflictsMore");
        QTest::qWait(100);
        QVERIFY2(builtRows(list, QStringLiteral("conflictRow")) + builtRows(list, QStringLiteral("skippedRow")) <= 40, "more rows built than a few screens hold");
        QCOMPARE(digits(conflictsMore->property("text").toString()), QStringLiteral("4800"));
        QVERIFY(conflictsMore->property("description").toString().contains(QStringLiteral("konedrivectl sync conflicts")));
        // At the end, the line that counts the rest of the skipped.
        QMetaObject::invokeMethod(list, "positionViewAtEnd");
        QTRY_VERIFY(shownRow("skippedMore"));
        auto *skippedMore = shownRow("skippedMore");
        QTest::qWait(100);
        QVERIFY2(builtRows(list, QStringLiteral("conflictRow")) + builtRows(list, QStringLiteral("skippedRow")) <= 40, "more rows built than a few screens hold");
        QCOMPARE(digits(skippedMore->property("text").toString()), QStringLiteral("4800"));
        QVERIFY(skippedMore->property("description").toString().contains(QStringLiteral("konedrivectl sync skipped")));

        // Three listing pages in a row: one more Skipped() a second later.
        const auto asked = fake.sync->calls.count(QStringLiteral("Skipped"));
        for (qulonglong count = 5001; count <= 5003; ++count) {
            fake.sync->folder->set({{QStringLiteral("SkippedCount"), QVariant::fromValue(count)}});
        }
        QTRY_COMPARE(sync->skippedCount(), 5003ULL);
        QTest::qWait(300);
        QCOMPARE(fake.sync->calls.count(QStringLiteral("Skipped")), asked);
        QTRY_COMPARE(fake.sync->calls.count(QStringLiteral("Skipped")), asked + 1);
        QTest::qWait(1200);
        QCOMPARE(fake.sync->calls.count(QStringLiteral("Skipped")), asked + 1);
        fake.stop();
    }
};

QTEST_MAIN(DialogsTest)

#include "dialogstest.moc"
