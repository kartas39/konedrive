#pragma once

// The structured types of an account's folder (the QtTypeName annotations of
// dbus/org.konedrive.{Folder,Transfers,UploadQueue,Conflicts,ActivityLog}.xml
// name them). qdbusxml2cpp takes one include, so this header carries them all.

#include "skippeditem.h"

#include <QDBusArgument>
#include <QDBusMetaType>
#include <QList>
#include <QMetaType>
#include <QString>

/// One entry of RecentActivity() and ActivityAdded: (unix time, kind, full path, detail).
struct KonedriveActivity {
    qint64 time = 0;
    QString kind;
    QString path;
    QString detail;
};
using KonedriveActivityList = QList<KonedriveActivity>;
Q_DECLARE_METATYPE(KonedriveActivity)

/// The same event: every field equal.
inline bool operator==(const KonedriveActivity &a, const KonedriveActivity &b)
{
    return a.time == b.time && a.kind == b.kind && a.path == b.path && a.detail == b.detail;
}

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveActivity &event)
{
    argument.beginStructure();
    argument << event.time << event.kind << event.path << event.detail;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveActivity &event)
{
    argument.beginStructure();
    argument >> event.time >> event.kind >> event.path >> event.detail;
    argument.endStructure();
    return argument;
}

/// One entry of Conflicts(): (unix time, original full path, full path of the copy kept
/// beside it, how it was kept: always "copy").
struct KonedriveConflict {
    qint64 time = 0;
    QString original;
    QString copy;
    QString kind;
};
using KonedriveConflictList = QList<KonedriveConflict>;
Q_DECLARE_METATYPE(KonedriveConflict)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveConflict &conflict)
{
    argument.beginStructure();
    argument << conflict.time << conflict.original << conflict.copy << conflict.kind;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveConflict &conflict)
{
    argument.beginStructure();
    argument >> conflict.time >> conflict.original >> conflict.copy >> conflict.kind;
    argument.endStructure();
    return argument;
}

/// One entry of the Transfers property: (full path, bytes done, bytes total).
struct KonedriveTransfer {
    QString path;
    qulonglong done = 0;
    qulonglong total = 0;
};
using KonedriveTransferList = QList<KonedriveTransfer>;
Q_DECLARE_METATYPE(KonedriveTransfer)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveTransfer &transfer)
{
    argument.beginStructure();
    argument << transfer.path << transfer.done << transfer.total;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveTransfer &transfer)
{
    argument.beginStructure();
    argument >> transfer.path >> transfer.done >> transfer.total;
    argument.endStructure();
    return argument;
}

/// The Overall property of Folder: (state, reason), as the daemon decided them.
struct KonedriveOverall {
    QString state;
    QString reason;
};
Q_DECLARE_METATYPE(KonedriveOverall)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveOverall &overall)
{
    argument.beginStructure();
    argument << overall.state << overall.reason;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveOverall &overall)
{
    argument.beginStructure();
    argument >> overall.state >> overall.reason;
    argument.endStructure();
    return argument;
}

/// One entry of Changes(): (seq, kind, full path, state, bytes sent, bytes in all, reason,
/// next try in unix seconds or 0). The window's use of it is W8b's.
struct KonedriveUploadQueueRow {
    qulonglong seq = 0;
    QString kind;
    QString path;
    QString state;
    qulonglong done = 0;
    qulonglong total = 0;
    QString reason;
    qint64 nextTry = 0;
};
using KonedriveUploadQueueList = QList<KonedriveUploadQueueRow>;
Q_DECLARE_METATYPE(KonedriveUploadQueueRow)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveUploadQueueRow &row)
{
    argument.beginStructure();
    argument << row.seq << row.kind << row.path << row.state << row.done << row.total << row.reason << row.nextTry;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveUploadQueueRow &row)
{
    argument.beginStructure();
    argument >> row.seq >> row.kind >> row.path >> row.state >> row.done >> row.total >> row.reason >> row.nextTry;
    argument.endStructure();
    return argument;
}

struct KonedriveRestoreHold {
    QString id;
    QString path;
    bool removing = false;
};
using KonedriveRestoreHoldList = QList<KonedriveRestoreHold>;
Q_DECLARE_METATYPE(KonedriveRestoreHold)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveRestoreHold &hold)
{
    argument.beginStructure();
    argument << hold.id << hold.path << hold.removing;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveRestoreHold &hold)
{
    argument.beginStructure();
    argument >> hold.id >> hold.path >> hold.removing;
    argument.endStructure();
    return argument;
}

struct KonedriveFileVersion {
    QString id;
    QString modifiedAt;
    QString modifiedBy;
    qlonglong size = -1;
};
using KonedriveFileVersionList = QList<KonedriveFileVersion>;
Q_DECLARE_METATYPE(KonedriveFileVersion)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveFileVersion &version)
{
    argument.beginStructure();
    argument << version.id << version.modifiedAt << version.modifiedBy << version.size;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveFileVersion &version)
{
    argument.beginStructure();
    argument >> version.id >> version.modifiedAt >> version.modifiedBy >> version.size;
    argument.endStructure();
    return argument;
}

/// One row of NotUploadedSummary(): (group, reason, count, bytes). Groups:
/// one-action, per-file, waiting.
struct KonedriveKeptBack {
    QString group;
    QString reason;
    uint count = 0;
    qulonglong bytes = 0;
};
using KonedriveKeptBackList = QList<KonedriveKeptBack>;
Q_DECLARE_METATYPE(KonedriveKeptBack)

inline QDBusArgument &operator<<(QDBusArgument &argument, const KonedriveKeptBack &row)
{
    argument.beginStructure();
    argument << row.group << row.reason << row.count << row.bytes;
    argument.endStructure();
    return argument;
}

inline const QDBusArgument &operator>>(const QDBusArgument &argument, KonedriveKeptBack &row)
{
    argument.beginStructure();
    argument >> row.group >> row.reason >> row.count >> row.bytes;
    argument.endStructure();
    return argument;
}

/// Registers every one of these types with QtDBus; safe to call more than once.
inline void registerKonedriveSyncTypes()
{
    qDBusRegisterMetaType<KonedriveSkippedItem>();
    qDBusRegisterMetaType<KonedriveSkippedList>();
    qDBusRegisterMetaType<KonedriveNotInFolderItem>();
    qDBusRegisterMetaType<KonedriveNotInFolderList>();
    qDBusRegisterMetaType<KonedriveActivity>();
    qDBusRegisterMetaType<KonedriveActivityList>();
    qDBusRegisterMetaType<KonedriveConflict>();
    qDBusRegisterMetaType<KonedriveConflictList>();
    qDBusRegisterMetaType<KonedriveOverall>();
    qDBusRegisterMetaType<KonedriveTransfer>();
    qDBusRegisterMetaType<KonedriveTransferList>();
    qDBusRegisterMetaType<KonedriveUploadQueueRow>();
    qDBusRegisterMetaType<KonedriveUploadQueueList>();
    qDBusRegisterMetaType<KonedriveRestoreHold>();
    qDBusRegisterMetaType<KonedriveRestoreHoldList>();
    qDBusRegisterMetaType<KonedriveFileVersion>();
    qDBusRegisterMetaType<KonedriveFileVersionList>();
    qDBusRegisterMetaType<KonedriveKeptBack>();
    qDBusRegisterMetaType<KonedriveKeptBackList>();
}
