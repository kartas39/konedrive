// Asks konedrived to keep files on this device or free up their space,
// without ever waiting for it.
//
// Pin, Unpin and FreeUp each take the whole selection in one D-Bus call
// (the Files interface's `Pin(as) -> u`, `Unpin(as) -> u` and `FreeUp(as) -> (u,t,u)`
// at `/org/konedrive/Accounts`, routed by path to the right account), unlike
// the old per-file Hydrate/Dehydrate this replaced: one call, one
// aggregate answer. The call
// is asynchronous and made with no reply timeout: freeing up a big folder can
// take far longer than D-Bus's default 25 seconds, and a call that timed out
// would report a failure while the work went on. A call to a daemon that is
// not running is answered by the bus at once; one that stops while a call
// waits is answered NoReply.
//
// The daemon is started on demand if it can be (it is D-Bus activatable):
// choosing "Always keep on this device" is an explicit request for it.
//
// A daemon that never answers must not cost Dolphin without bound: each
// waiting call holds a few KB, and on a dbus-daemon bus the calls count
// against the pending-reply budget of Dolphin's own connection. So a path
// that is still waiting (in an earlier call not yet answered) is not sent
// again, and no more than MaxCallsInFlight paths wait at once; the paths left
// out are named in the message. Paths not already waiting and under the cap
// are still sent together, in the one call this operation makes.
//
// What the menu offers is the daemon's to say: Menu(as) -> a{sv}, one call for
// the selection each time a menu is built (askMenu() below). It is as
// asynchronous as the others -- the menu is shown at once and its entries are
// set when the answer comes -- but, unlike them, it never starts the daemon (a
// right click is not a request for it) and gives up after
// MenuAnswerTimeoutMs. No answer means no entries; nothing is decided here
// from the marks instead.
//
// "Open in OneDrive" is the same kind of call, WebUrl(s) -> s for one path:
// the daemon asks OneDrive for the address, which takes as long as the
// network does, and this class only hands the address on. It opens nothing.

#pragma once

#include "refusaltext.h"

#include <QDBusConnection>
#include <QDBusArgument>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QVariantMap>

#include <functional>
#include <limits>
#include <optional>

namespace konedrive
{

/// What Files.Menu answers about a selection (dbus/org.konedrive.Files.xml):
/// what the context menu shows, and what its entries then ask for.
struct MenuAnswer {
    enum class AlwaysKeep {
        Hidden,
        Off,
        On,
    };
    enum class Offer {
        Hidden,
        Enabled,
        Disabled,
    };

    /// Why "Free up space" is disabled.
    enum class FreeUpWhy {
        /// Not disabled, or for a reason this plugin does not know.
        NotSaid,
        NotUploaded,
    };

    /// What Pin(), Unpin() or FreeUp() is called with.
    QStringList paths;
    AlwaysKeep alwaysKeep = AlwaysKeep::Hidden;
    Offer freeUp = Offer::Hidden;
    FreeUpWhy freeUpWhy = FreeUpWhy::NotSaid;
    Offer openOnline = Offer::Hidden;
    /// What WebUrl() is called with.
    QString openOnlinePath;
    QString versionHistoryPath;
};

struct FileVersion {
    QString id;
    QString modifiedAt;
    QString modifiedBy;
    qlonglong size = -1;
};

struct FileHistory {
    QString driveId;
    QString itemId;
    QString etag;
    QString restoreBlocked;
    QList<FileVersion> versions;
    QString restoreHold;
};

QDBusArgument &operator<<(QDBusArgument &argument, const FileVersion &version);
const QDBusArgument &operator>>(const QDBusArgument &argument, FileVersion &version);
void registerVersionTypes();

/// A property of the heading of KOneDrive's entries in a menu: true while
/// the entries wait for the daemon's answer, false once they are set from it
/// (or hidden for the lack of one).
inline constexpr char WaitingProperty[] = "konedriveWaiting";

/// The answer out of the daemon's map. A key that is missing, or a value this
/// plugin does not know, hides its entry; so does an entry with nothing to
/// call the daemon with.
MenuAnswer menuAnswerFrom(const QVariantMap &answer);

class SyncClient : public QObject
{
    Q_OBJECT

public:
    static const QString ServiceName;
    static const QString ObjectPath;
    static const QString InterfaceName;
    /// DBUS_TIMEOUT_INFINITE.
    static constexpr int CallTimeout = std::numeric_limits<int>::max();
    /// How long failures of one request are gathered into one message
    /// before it is shown, unless every file has been answered sooner.
    static constexpr int ReportDelayMs = 300;
    /// Calls waiting for the daemon at once, per Dolphin window.
    static constexpr int MaxCallsInFlight = 1000;

    /// How long an answer to Menu is waited for before the entries are hidden.
    static constexpr int MenuAnswerTimeoutMs = 2000;

    explicit SyncClient(const QDBusConnection &bus, QObject *parent = nullptr);

    /// Menu(paths), asked without waiting: `answered` is called later, on the
    /// event loop, with what the daemon says the menu may offer for the
    /// selection -- or with `std::nullopt` when it is not running, answers
    /// with an error, or has not answered within MenuAnswerTimeoutMs, and
    /// when there is no session bus to ask on (the call is then never sent,
    /// and the answer does not wait for the timeout). The message carries no
    /// auto-start: this never starts the daemon.
    ///
    /// The call belongs to `context`: once that is destroyed, `answered` is
    /// never called.
    void askMenu(const QStringList &paths, QObject *context, const std::function<void(const std::optional<MenuAnswer> &)> &answered);

    /// One Pin(paths) or FreeUp(paths) call for every path not already
    /// waiting and not past the cap; those are reported along with whatever
    /// refusal the call itself comes back with. Operation::OpenOnline is
    /// WebUrl(path), for the first path alone, under the same rules; its
    /// answer is announced with webUrlReady().
    void start(Operation operation, const QStringList &paths);

    void askVersions(const QString &path, QObject *context, const std::function<void(const FileHistory &, const QString &error)> &answered);
    void clearRestoreHold(const QString &path, const FileHistory &history, QObject *context, const std::function<void(const QString &error)> &answered);
    void restoreVersion(const QString &path, const FileHistory &history, const QString &id, QObject *context, const std::function<void(const QString &error)> &answered);

Q_SIGNALS:
    /// A message for the user about files the daemon did not do what was
    /// asked for. Nothing is emitted for files it did.
    void failed(const QString &message);
    /// WebUrl(path) answered: `url` is the address of `path`'s page in
    /// OneDrive, for whoever asked to open it.
    void webUrlReady(const QString &path, const QString &url);

private:
    QDBusConnection m_bus;
    /// Files whose call has been sent and not answered yet.
    QSet<QString> m_waiting;
};

} // namespace konedrive
