#include "synccontroller.h"

#include "activityloginterface.h"
#include "conflictsinterface.h"
#include "folderinterface.h"
#include "foldertext.h"
#include "generated/reasontexts.h"
#include "skipreasons.h"
#include "uploadqueueinterface.h"

#include <QDBusArgument>
#include <QDBusError>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDBusServiceWatcher>
#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QFileInfo>
#include <QLocale>
#include <QTimer>

#include <KIO/OpenFileManagerWindowJob>
#include <KLocalizedString>

#include <algorithm>
#include <limits>
#include <memory>

namespace
{
// The most gigabytes of free space to keep the account page's box takes.
constexpr qulonglong FreeSpaceReserveLimit = 100000;
}

const QString SyncController::ServiceName = QStringLiteral("org.konedrive.Daemon");
const QString SyncController::FolderInterface = QStringLiteral("org.konedrive.Folder");
const QString SyncController::TransfersInterface = QStringLiteral("org.konedrive.Transfers");
const QString SyncController::UploadQueueInterface = QStringLiteral("org.konedrive.UploadQueue");
const QString SyncController::ConflictsInterface = QStringLiteral("org.konedrive.Conflicts");
const QString SyncController::LocalScanInterface = QStringLiteral("org.konedrive.LocalScan");
const QString SyncController::ActivityLogInterface = QStringLiteral("org.konedrive.ActivityLog");
const QStringList SyncController::PropertyInterfaces = {FolderInterface, TransfersInterface, UploadQueueInterface, ConflictsInterface, LocalScanInterface};

SyncController::SyncController(const QString &path, QObject *parent)
    : SyncController(QDBusConnection::sessionBus(), path, parent)
{
}

SyncController::SyncController(const QDBusConnection &bus, const QString &path, QObject *parent)
    : QObject(parent)
    , m_bus(bus)
    , m_path(path)
    , m_folder(new OrgKonedriveFolderInterface(ServiceName, path, bus, this))
    , m_queue(new OrgKonedriveUploadQueueInterface(ServiceName, path, bus, this))
    , m_conflictsIface(new OrgKonedriveConflictsInterface(ServiceName, path, bus, this))
    , m_activityLog(new OrgKonedriveActivityLogInterface(ServiceName, path, bus, this))
    , m_watcher(new QDBusServiceWatcher(ServiceName, bus, QDBusServiceWatcher::WatchForOwnerChange, this))
    , m_transfers(new TransferModel(this))
    , m_activity(new ActivityModel(this))
    , m_conflicts(new ConflictModel(this))
    , m_uploads(new TransferModel(this))
    , m_sampler(new QTimer(this))
    , m_notUploadedSoon(new QTimer(this))
{
    registerKonedriveSyncTypes();
    // The counts are coalesced to a few changes a second (up to 4, during a
    // bulk upload): what is kept back is read at most once a second, so its
    // refresh never piles up behind the daemon's signals.
    m_notUploadedSoon->setSingleShot(true);
    connect(m_notUploadedSoon, &QTimer::timeout, this, &SyncController::loadNotUploaded);
    // The charts' history: one sample a second, whether or not the daemon said anything,
    // so that an idle line decays to 0.
    for (auto &history : m_history) {
        history.reserve(HistoryLength);
        for (int i = 0; i < HistoryLength; ++i) {
            history.append(0.0);
        }
    }
    m_sampler->setInterval(1000);
    connect(m_sampler, &QTimer::timeout, this, &SyncController::sampleHistory);
    m_sampler->start();
    m_bus.connect(ServiceName,
                  m_path,
                  QStringLiteral("org.freedesktop.DBus.Properties"),
                  QStringLiteral("PropertiesChanged"),
                  this,
                  SLOT(onPropertiesChanged(QString, QVariantMap, QStringList)));
    m_bus.connect(ServiceName, m_path, ActivityLogInterface, QStringLiteral("Added"), this, SLOT(onActivityAdded(qlonglong, QString, QString, QString)));
    connect(m_watcher, &QDBusServiceWatcher::serviceOwnerChanged, this, [this](const QString &, const QString &, const QString &newOwner) {
        if (newOwner.isEmpty()) {
            setServiceAvailable(false);
            // M8: nothing will update these again until the daemon is back;
            // a stale row would otherwise look like a download still going.
            m_transfers->setTransfers({});
            m_downloadSpeed = m_uploadSpeed = 0;
            m_activeDownloads = m_activeUploads = m_thumbnailDownloads = 0;
            m_poolInUse = m_largeFiles = m_largeTransfers = m_retryAfter = 0;
            m_retryAfterRefusal.clear();
            m_downloadLeftCount = m_uploadLeftCount = 0;
            m_downloadLeftBytes = m_downloadDoneBytes = m_uploadLeftBytes = m_uploadDoneBytes = 0;
            m_downloadTimeLeft = m_uploadTimeLeft = 0;
            m_uploads->setTransfers({});
            m_notUploadedKnown = false;
            m_restoreHolds.clear();
            Q_EMIT restoreHoldsChanged();
        } else {
            fetchAll();
        }
    });
    fetchAll();
}

void SyncController::fetchAll()
{
    // One GetAll per interface; the service is there once every one has answered, and
    // not while any failed. The answers of an earlier fetchAll() still apply their
    // values, but only this one's decide.
    const int fetch = ++m_fetches;
    auto left = std::make_shared<int>(int(PropertyInterfaces.size()));
    auto failed = std::make_shared<bool>(false);
    for (const QString &interfaceName : PropertyInterfaces) {
        auto message = QDBusMessage::createMethodCall(ServiceName, m_path, QStringLiteral("org.freedesktop.DBus.Properties"), QStringLiteral("GetAll"));
        message << interfaceName;
        auto *watcher = new QDBusPendingCallWatcher(m_bus.asyncCall(message), this);
        connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, interfaceName, fetch, left, failed](QDBusPendingCallWatcher *w) {
            w->deleteLater();
            const QDBusPendingReply<QVariantMap> reply = *w;
            if (reply.isError()) {
                *failed = true;
            } else {
                applyProperties(interfaceName, reply.value());
            }
            if (--*left > 0 || fetch != m_fetches) {
                return;
            }
            if (*failed) {
                setServiceAvailable(false);
                return;
            }
            setServiceAvailable(true);
            loadActivity();
            loadConflicts();
        });
    }
}

void SyncController::onPropertiesChanged(const QString &interfaceName, const QVariantMap &changed, const QStringList &invalidated)
{
    if (!PropertyInterfaces.contains(interfaceName)) {
        return;
    }
    applyProperties(interfaceName, changed);
    if (!invalidated.isEmpty()) {
        fetchAll();
    }
}

void SyncController::applyProperties(const QString &interfaceName, const QVariantMap &p)
{
    const auto text = [&p](const char *key, QString &field) {
        if (const auto it = p.constFind(QLatin1String(key)); it != p.constEnd()) {
            field = it->toString();
        }
    };
    const auto number = [&p](const char *key, qulonglong &field) {
        if (const auto it = p.constFind(QLatin1String(key)); it != p.constEnd()) {
            field = it->toULongLong();
        }
    };
    const auto count = [&p](const char *key, uint &field) {
        if (const auto it = p.constFind(QLatin1String(key)); it != p.constEnd()) {
            field = it->toUInt();
        }
    };
    const auto time = [&p](const char *key, qlonglong &field) {
        if (const auto it = p.constFind(QLatin1String(key)); it != p.constEnd()) {
            field = it->toLongLong();
        }
    };
    const QString previousRoot = m_rootPath;
    const uint previousConflicts = m_conflictCount;
    if (interfaceName == FolderInterface) {
        text("Path", m_rootPath);
        text("State", m_rootState);
        text("Source", m_rootSource);
        // LastError is not read: what the window says of trouble is these three.
        if (const auto it = p.constFind(QLatin1String("Overall")); it != p.constEnd()) {
            const KonedriveOverall overall = it->canConvert<QDBusArgument>() ? qdbus_cast<KonedriveOverall>(it->value<QDBusArgument>()) : it->value<KonedriveOverall>();
            m_overallState = overall.state;
            m_overallReason = overall.reason;
        }
        text("Trouble", m_trouble);
        text("NotUpdated", m_notUpdated);
        number("ItemsListed", m_itemsListed);
        number("SkippedCount", m_skippedCount);
        number("LocalBytes", m_localBytes);
        time("LastChecked", m_lastChecked);
        count("PinnedCount", m_pinnedCount);
        number("PinnedBytes", m_pinnedBytes);
        if (const auto it = p.constFind(QLatin1String("Paused")); it != p.constEnd()) {
            m_paused = it->toBool();
        }
        time("PausedUntil", m_pausedUntil);
        if (const auto it = p.constFind(QLatin1String("IgnorePatterns")); it != p.constEnd()) {
            m_ignorePatterns = it->toStringList();
        }
        text("HeldBack", m_heldBack);
        if (const auto it = p.constFind(QLatin1String("Writable")); it != p.constEnd()) {
            m_writable = it->toBool();
        }
        text("LiveChanges", m_liveChanges);
        if (const auto it = p.constFind(QLatin1String("Thumbnails")); it != p.constEnd()) {
            m_thumbnails = it->toBool();
        }
        if (const auto it = p.constFind(QLatin1String("FreeSpaceReserve")); it != p.constEnd()) {
            m_freeSpaceReserve = int(qMin<qulonglong>(it->toULongLong(), FreeSpaceReserveLimit));
        }
    } else if (interfaceName == TransfersInterface) {
        // A structured value inside a{sv} arrives as a QDBusArgument.
        const auto transfers = [](const QVariant &value) {
            return value.canConvert<QDBusArgument>() ? qdbus_cast<KonedriveTransferList>(value.value<QDBusArgument>()) : value.value<KonedriveTransferList>();
        };
        if (const auto it = p.constFind(QLatin1String("Downloads")); it != p.constEnd()) {
            m_transfers->setTransfers(transfers(*it));
        }
        if (const auto it = p.constFind(QLatin1String("Uploads")); it != p.constEnd()) {
            m_uploads->setTransfers(transfers(*it));
        }
        number("DownloadSpeed", m_downloadSpeed);
        number("UploadSpeed", m_uploadSpeed);
        count("ActiveDownloads", m_activeDownloads);
        count("ActiveUploads", m_activeUploads);
        count("ThumbnailDownloads", m_thumbnailDownloads);
        count("PoolInUse", m_poolInUse);
        count("PoolSize", m_poolSize);
        count("PoolCeiling", m_poolCeiling);
        count("LargeFiles", m_largeFiles);
        count("LargeStreams", m_largeTransfers);
        count("LargeStreamLimit", m_largeLimit);
        count("RetryAfter", m_retryAfter);
        text("RetryAfterRefusal", m_retryAfterRefusal);
        count("DownloadLeftCount", m_downloadLeftCount);
        number("DownloadLeftBytes", m_downloadLeftBytes);
        number("DownloadDoneBytes", m_downloadDoneBytes);
        count("DownloadTimeLeft", m_downloadTimeLeft);
        count("UploadLeftCount", m_uploadLeftCount);
        number("UploadLeftBytes", m_uploadLeftBytes);
        number("UploadDoneBytes", m_uploadDoneBytes);
        count("UploadTimeLeft", m_uploadTimeLeft);
    } else if (interfaceName == UploadQueueInterface) {
        count("PendingCount", m_pendingCount);
        number("PendingBytes", m_pendingBytes);
        count("BlockedCount", m_blockedCount);
        if (const auto it = p.constFind(QLatin1String("QuotaFull")); it != p.constEnd()) {
            m_quotaFull = it->toBool();
        }
        count("QuotaWaitingCount", m_spaceWaitingCount);
        number("QuotaWaitingBytes", m_spaceWaitingBytes);
        count("TooBigCount", m_tooBigCount);
    } else if (interfaceName == ConflictsInterface) {
        count("Count", m_conflictCount);
    } else if (interfaceName == LocalScanInterface) {
        text("State", m_scanState);
        text("Reason", m_scanReason);
        time("Started", m_scanStarted);
    }
    Q_EMIT syncChanged();
    // Registered or forgotten: what a call could not do was about the folder before.
    if (m_rootPath != previousRoot) {
        setActionError(QString());
    }

    // GetAll's own answer loads the lists (fetchAll); a change on the way loads them again.
    if (!m_serviceAvailable) {
        return;
    }
    if (m_rootPath != previousRoot) {
        // Registered or forgotten: the daemon's lists start over.
        loadActivity();
        loadConflicts();
    } else if (m_conflictCount != previousConflicts) {
        loadConflicts();
    }
}

void SyncController::sampleHistory()
{
    const double now[4] = {double(m_downloadSpeed), double(m_uploadSpeed), double(m_activeDownloads), double(m_activeUploads)};
    bool changed = false;
    for (int i = 0; i < 4; ++i) {
        // An idle history that stays idle is not news.
        const auto nonZero = [](const QVariant &sample) {
            return sample.toDouble() != 0.0;
        };
        if (now[i] != 0.0 || std::any_of(m_history[i].cbegin(), m_history[i].cend(), nonZero)) {
            changed = true;
        }
    }
    if (!changed) {
        return;
    }
    for (int i = 0; i < 4; ++i) {
        m_history[i].removeFirst();
        m_history[i].append(now[i]);
    }
    Q_EMIT historyChanged();
}

void SyncController::onActivityAdded(qlonglong time, const QString &kind, const QString &path, const QString &detail)
{
    const KonedriveActivity event{time, kind, path, detail};
    // M9: the daemon stores an event before it signals it, so a Recent()
    // reply already on its way back can already hold this one (loadActivity's
    // merge only guards the opposite order). Prepending it again would list
    // it twice.
    if (!m_activity->contains(event)) {
        m_activity->prepend(event);
    }
    if (m_activityLoads > 0) {
        // Recent() is on its way and may not have this one.
        m_liveDuringLoad << event;
    }
    Q_EMIT activityAdded(time, kind, path, detail);
}

void SyncController::setServiceAvailable(bool available)
{
    if (m_serviceAvailable == available) {
        return;
    }
    m_serviceAvailable = available;
    Q_EMIT serviceAvailableChanged();
}

void SyncController::setActionError(const QString &message)
{
    if (m_actionError == message) {
        return;
    }
    m_actionError = message;
    Q_EMIT actionErrorChanged();
}

void SyncController::call(const QDBusPendingCall &pending,
                          std::function<void(const QDBusPendingCall &)> onSuccess,
                          bool resetError)
{
    if (resetError) {
        setActionError(QString());
    }
    auto *watcher = new QDBusPendingCallWatcher(pending, this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, onSuccess](QDBusPendingCallWatcher *w) {
        w->deleteLater();
        if (w->isError()) {
            setActionError(w->error().message());
            return;
        }
        if (onSuccess) {
            onSuccess(*w);
        }
    });
}

void SyncController::quietly(const QDBusPendingCall &pending, std::function<void(const QDBusPendingCall &)> onSuccess)
{
    auto *watcher = new QDBusPendingCallWatcher(pending, this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [onSuccess](QDBusPendingCallWatcher *w) {
        w->deleteLater();
        // A daemon without these lists (older than) answers
        // UnknownMethod: the window shows them empty, not an error.
        if (!w->isError()) {
            onSuccess(*w);
        }
    });
}

QString SyncController::rootPathText() const
{
    return folderText(m_rootPath);
}

void SyncController::chooseFolder(const QUrl &folder)
{
    const QString path = folder.toLocalFile();
    // A folder named in the dialog may not be there yet: Register opens what it
    // is given. Only the folder itself is made, never a directory above it.
    if (!QFileInfo::exists(path) && !QDir().mkdir(path)) {
        setActionError(i18n("%1 could not be made.", path));
        return;
    }
    // M6: no timeout, as FreeUpSpace has — Register can take a while
    // (the initial listing starts under it), so it bypasses the generated
    // proxy (whose timeout is shared with every other call on m_folder).
    auto message = QDBusMessage::createMethodCall(ServiceName, m_path, FolderInterface, QStringLiteral("Register"));
    message << path;
    call(m_bus.asyncCall(message, std::numeric_limits<int>::max()));
}

void SyncController::forget()
{
    forgetThen({});
}

void SyncController::forgetThen(std::function<void()> then)
{
    // Never refused for what is unsent: the page warns with readUnsentCount() before it calls.
    // M6: no timeout, as Register and FreeUpSpace have.
    const auto message = QDBusMessage::createMethodCall(ServiceName, m_path, FolderInterface, QStringLiteral("Unregister"));
    call(m_bus.asyncCall(message, std::numeric_limits<int>::max()), [then](const QDBusPendingCall &) {
        if (then) {
            then();
        }
    });
}

void SyncController::readUnsentCount()
{
    auto *watcher = new QDBusPendingCallWatcher(m_queue->UnsentCount(), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this](QDBusPendingCallWatcher *w) {
        w->deleteLater();
        const QDBusPendingReply<qulonglong> reply = *w;
        Q_EMIT unsentCountRead(reply.isError() ? 0 : reply.value());
    });
}

void SyncController::refresh()
{
    call(m_folder->Refresh());
}

void SyncController::loadSkipped()
{
    // M7: an incidental background reload (the Skipped page reloads itself
    // whenever it is shown or skippedCount changes) must never wipe out an
    // actionError the user has not seen yet.
    call(
        m_folder->Skipped(),
        [this](const QDBusPendingCall &pending) {
            const QDBusPendingReply<KonedriveNotInFolderList> reply = pending;
            m_skipped.clear();
            for (const KonedriveNotInFolderItem &item : reply.value()) {
                // An item that is still on this computer says so, and what keeps it.
                const QString stillHere = stillHereSentence(item.waits);
                QString why = stillHere.isEmpty() ? skipReasonText(item.reason) : skipReasonText(item.reason) + QLatin1Char(' ') + stillHere;
                if (!item.here.isEmpty()) {
                    why += QLatin1Char(' ') + i18n("It is at %1.", item.here);
                }
                m_skipped << QVariantMap{{QStringLiteral("path"), item.path}, {QStringLiteral("reason"), item.reason}, {QStringLiteral("why"), why}, {QStringLiteral("waits"), item.waits}, {QStringLiteral("here"), item.here}};
            }
            Q_EMIT skippedChanged();
        },
        false);
}

void SyncController::openFolder()
{
    if (!m_rootPath.isEmpty()) {
        QDesktopServices::openUrl(QUrl::fromLocalFile(m_rootPath));
    }
}

void SyncController::openOnWeb()
{
    if (m_rootPath.isEmpty()) {
        return;
    }
    // Files.WebUrl answers the folder itself with the address of the drive's root.
    auto message = QDBusMessage::createMethodCall(ServiceName, QStringLiteral("/org/konedrive/Accounts"), QStringLiteral("org.konedrive.Files"), QStringLiteral("WebUrl"));
    message << m_rootPath;
    call(m_bus.asyncCall(message), [](const QDBusPendingCall &pending) {
        const QDBusPendingReply<QString> reply = pending;
        QDesktopServices::openUrl(QUrl(reply.value()));
    });
}

void SyncController::unpinAll()
{
    if (m_rootPath.isEmpty()) {
        return;
    }
    auto message = QDBusMessage::createMethodCall(ServiceName, QStringLiteral("/org/konedrive/Accounts"), QStringLiteral("org.konedrive.Files"), QStringLiteral("Unpin"));
    message << QStringList{m_rootPath};
    call(m_bus.asyncCall(message));
}

void SyncController::loadActivity()
{
    ++m_activityLoads;
    auto *watcher = new QDBusPendingCallWatcher(m_activityLog->Recent(ActivityModel::Capacity), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this](QDBusPendingCallWatcher *w) {
        w->deleteLater();
        --m_activityLoads;
        const QDBusPendingReply<KonedriveActivityList> reply = *w;
        // A daemon without Recent (older than) leaves the list as it is.
        if (!reply.isError()) {
            // The answer, plus what was signalled while it was on its way and
            // is not in it (signalled before stored), each once.
            KonedriveActivityList events = reply.value();
            for (const KonedriveActivity &live : std::as_const(m_liveDuringLoad)) {
                if (!events.contains(live)) {
                    events << live;
                }
            }
            std::stable_sort(events.begin(), events.end(), [](const KonedriveActivity &a, const KonedriveActivity &b) {
                return a.time > b.time;
            });
            m_activity->setEvents(events);
        }
        if (m_activityLoads == 0) {
            m_liveDuringLoad.clear();
        }
    });
}

void SyncController::loadConflicts()
{
    quietly(m_conflictsIface->List(), [this](const QDBusPendingCall &pending) {
        const QDBusPendingReply<KonedriveConflictList> reply = pending;
        m_conflicts->setConflicts(reply.value());
    });
}

void SyncController::dismissConflict(const QString &copyPath)
{
    call(m_conflictsIface->Dismiss(copyPath), [this](const QDBusPendingCall &) {
        loadConflicts();
    });
}

void SyncController::freeUpSpace()
{
    if (m_freeingUp) {
        return;
    }
    m_freeingUp = true;
    m_freeUpResult.clear();
    Q_EMIT freeUpResultChanged();
    // Dehydrating a large folder can take minutes: no D-Bus timeout (INT_MAX
    // is libdbus's "infinite"), where the generated proxy would give up at 25 s.
    const auto message = QDBusMessage::createMethodCall(ServiceName, m_path, FolderInterface, QStringLiteral("FreeUpSpace"));
    auto *watcher = new QDBusPendingCallWatcher(m_bus.asyncCall(message, std::numeric_limits<int>::max()), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this](QDBusPendingCallWatcher *w) {
        w->deleteLater();
        m_freeingUp = false;
        const QDBusPendingReply<uint, qulonglong> reply = *w;
        if (reply.isError()) {
            m_freeUpResult = i18n("Could not free up space: %1", reply.error().message());
        } else {
            const uint files = reply.argumentAt<0>();
            const qulonglong bytes = reply.argumentAt<1>();
            m_freeUpResult = files == 0 ? i18n("Nothing was freed up.")
                                        : i18np("Freed 1 file (%2).", "Freed %1 files (%2).", files, QLocale().formattedDataSize(qint64(bytes)));
        }
        Q_EMIT freeUpResultChanged();
    });
}

void SyncController::clearFreeUpResult()
{
    if (m_freeUpResult.isEmpty()) {
        return;
    }
    m_freeUpResult.clear();
    Q_EMIT freeUpResultChanged();
}

void SyncController::setCallTimeout(int ms)
{
    m_folder->setTimeout(ms);
    m_queue->setTimeout(ms);
    m_conflictsIface->setTimeout(ms);
    m_activityLog->setTimeout(ms);
}

void SyncController::showInFolder(const QString &path)
{
    if (!path.isEmpty()) {
        KIO::highlightInFileManager({QUrl::fromLocalFile(path)});
    }
}

void SyncController::retry()
{
    fetchAll();
}

void SyncController::pause(uint seconds)
{
    call(m_folder->Pause(seconds));
}

void SyncController::resume()
{
    call(m_folder->Resume());
}

void SyncController::syncAnyway()
{
    call(m_folder->SyncAnyway());
}

void SyncController::setThumbnails(bool on)
{
    call(m_folder->SetThumbnails(on));
}

void SyncController::setFreeSpaceReserve(int gigabytes)
{
    call(m_folder->SetFreeSpaceReserve(qulonglong(qMax(gigabytes, 0))));
}

void SyncController::setIgnorePatterns(const QStringList &patterns)
{
    // It runs a scan of the whole folder before it answers: no timeout.
    auto message = QDBusMessage::createMethodCall(ServiceName, m_path, FolderInterface, QStringLiteral("SetIgnorePatterns"));
    message << patterns;
    call(m_bus.asyncCall(message, std::numeric_limits<int>::max()));
}

void SyncController::addIgnorePattern(const QString &pattern)
{
    const QString trimmed = pattern.trimmed();
    if (trimmed.isEmpty() || m_ignorePatterns.contains(trimmed)) {
        return;
    }
    setIgnorePatterns(m_ignorePatterns + QStringList{trimmed});
}

void SyncController::removeIgnorePattern(const QString &pattern)
{
    QStringList patterns = m_ignorePatterns;
    if (patterns.removeAll(pattern) > 0) {
        setIgnorePatterns(patterns);
    }
}

void SyncController::reviewRestoreHold(const QString &id)
{
    call(m_queue->ReviewRestoreHold(id), [this, id](const QDBusPendingCall &pending) {
        const QDBusPendingReply<QString, QString, bool, KonedriveFileVersionList, QString> reply = pending;
        QStringList versions;
        QStringList versionIds;
        for (const auto &version : reply.argumentAt<3>()) {
            QStringList details{version.id};
            const QDateTime modified = QDateTime::fromString(version.modifiedAt, Qt::ISODate);
            if (modified.isValid()) {
                details.append(QLocale().toString(modified.toLocalTime(), QLocale::ShortFormat));
            }
            if (!version.modifiedBy.isEmpty()) {
                details.append(version.modifiedBy);
            }
            versionIds.append(version.id);
            versions.append(details.join(QStringLiteral(" · ")));
        }
        Q_EMIT restoreHoldReviewed({
            {QStringLiteral("id"), id},
            {QStringLiteral("path"), reply.argumentAt<0>()},
            {QStringLiteral("etag"), reply.argumentAt<1>()},
            {QStringLiteral("removing"), reply.argumentAt<2>()},
            {QStringLiteral("versions"), versions},
            {QStringLiteral("versionIds"), versionIds},
            {QStringLiteral("kind"), reply.argumentAt<4>()},
        });
    });
}

void SyncController::clearRestoreHold(const QString &id, const QString &etag, bool removing)
{
    call(m_queue->ClearRestoreHold(id, etag, removing), [this](const QDBusPendingCall &) {
        m_restoreHoldsLast.invalidate();
        loadRestoreHolds();
        loadNotUploaded();
    });
}

void SyncController::useLiveRestoreCopy(const QString &id, const QString &etag, bool removing)
{
    call(m_queue->UseLiveRestoreCopy(id, etag, removing), [this](const QDBusPendingCall &) {
        m_restoreHoldsLast.invalidate();
        loadRestoreHolds();
    });
}

void SyncController::restoreHeldVersion(const QString &id, const QString &etag, const QString &version)
{
    auto message = QDBusMessage::createMethodCall(ServiceName, m_path, UploadQueueInterface, QStringLiteral("RestoreHeldVersion"));
    message << id << etag << version;
    call(m_bus.asyncCall(message, std::numeric_limits<int>::max()), [this](const QDBusPendingCall &) {
        m_restoreHoldsLast.invalidate();
        loadRestoreHolds();
    });
}

void SyncController::loadRestoreHolds()
{
    if (!m_serviceAvailable || m_restoreHoldsPending
        || (m_restoreHoldsLast.isValid() && m_restoreHoldsLast.elapsed() < 1000)) {
        return;
    }
    m_restoreHoldsLast.start();
    m_restoreHoldsPending = true;
    auto *watcher = new QDBusPendingCallWatcher(m_queue->RestoreHolds(), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this](QDBusPendingCallWatcher *w) {
        w->deleteLater();
        m_restoreHoldsPending = false;
        const QDBusPendingReply<KonedriveRestoreHoldList> reply = *w;
        if (!m_serviceAvailable || reply.isError()) {
            return;
        }
        QVariantList holds;
        for (const auto &hold : reply.value()) {
            holds.append(QVariantMap{{QStringLiteral("id"), hold.id}, {QStringLiteral("path"), hold.path}, {QStringLiteral("removing"), hold.removing}});
        }
        if (m_restoreHolds != holds) {
            m_restoreHolds = holds;
            Q_EMIT restoreHoldsChanged();
        }
    });
}

void SyncController::loadNotUploaded()
{
    if (!m_serviceAvailable || m_notUploadedSoon->isActive()) {
        return;
    }
    // With thousands of changes kept back the daemon reads its whole queue
    // for this: once a second at most, however often the counts move.
    if (m_notUploadedLast.isValid() && m_notUploadedLast.elapsed() < 1000) {
        m_notUploadedSoon->start(int(1000 - m_notUploadedLast.elapsed()));
        return;
    }
    m_notUploadedLast.start();
    // Refused Unsupported for a folder not connected to OneDrive, and
    // UnknownMethod by an older daemon: nothing is shown as kept back.
    quietly(m_queue->NotUploadedSummary(), [this](const QDBusPendingCall &pending) {
        const QDBusPendingReply<KonedriveKeptBackList> reply = pending;
        m_notUploadedSummary.clear();
        m_blockedBytes = 0;
        QSet<QString> reasons;
        for (const KonedriveKeptBack &row : reply.value()) {
            reasons.insert(row.reason);
            if (row.group == QLatin1String("one-action") || row.group == QLatin1String("per-file")) {
                m_blockedBytes += row.bytes;
            }
            m_notUploadedSummary << QVariantMap{{QStringLiteral("group"), row.group},
                                                {QStringLiteral("reason"), row.reason},
                                                {QStringLiteral("count"), row.count},
                                                {QStringLiteral("bytes"), row.bytes},
                                                {QStringLiteral("why"), uploadReasonText(row.reason)}};
        }
        m_notUploadedKnown = true;
        Q_EMIT notUploadedChanged();
        // A reason gone from the summary has no files left to show.
        bool dropped = false;
        for (auto it = m_notUploadedFiles.begin(); it != m_notUploadedFiles.end();) {
            if (reasons.contains(it.key())) {
                ++it;
            } else {
                it = m_notUploadedFiles.erase(it);
                dropped = true;
            }
        }
        if (dropped) {
            Q_EMIT notUploadedFilesChanged();
        }
    });
    for (const QString &reason : std::as_const(m_filesShown)) {
        loadNotUploadedFiles(reason);
    }
}

void SyncController::setNotUploadedFilesShown(const QString &reason, bool shown)
{
    if (!shown) {
        m_filesShown.remove(reason);
        return;
    }
    m_filesShown.insert(reason);
    loadNotUploadedFiles(reason);
}

void SyncController::loadNotUploadedFiles(const QString &reason)
{
    if (!m_serviceAvailable) {
        return;
    }
    quietly(m_queue->NotUploadedFiles(reason, PerFileCap), [this, reason](const QDBusPendingCall &pending) {
        const QDBusPendingReply<KonedriveSkippedList, uint> reply = pending;
        QVariantList items;
        for (const KonedriveSkippedItem &item : reply.argumentAt<0>()) {
            items << QVariantMap{{QStringLiteral("path"), item.path}, {QStringLiteral("reason"), item.reason}, {QStringLiteral("why"), uploadReasonText(item.reason)}};
        }
        m_notUploadedFiles.insert(reason, QVariantMap{{QStringLiteral("items"), items}, {QStringLiteral("total"), reply.argumentAt<1>()}});
        Q_EMIT notUploadedFilesChanged();
    });
}

void SyncController::showBoth(const QString &first, const QString &second)
{
    KIO::highlightInFileManager({QUrl::fromLocalFile(first), QUrl::fromLocalFile(second)});
}

