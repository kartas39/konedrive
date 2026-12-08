#include "filestate.h"

#include <QFile>
#include <QHash>

#include <cerrno>
#include <climits>
#include <string_view>

#include <sys/stat.h>
#include <sys/xattr.h>
#include <unistd.h>

namespace konedrive
{

FileState readFileState(const QString &path)
{
    const QByteArray native = QFile::encodeName(path);
    struct stat info {
    };
    if (::lstat(native.constData(), &info) != 0 || !S_ISREG(info.st_mode)) {
        return FileState::NotAFile;
    }

    // The longest value is "online-only"; anything that does not fit is not
    // a state this plugin knows.
    char value[32];
    const ssize_t size = ::lgetxattr(native.constData(), StateAttribute, value, sizeof value);
    if (size < 0) {
        // ENODATA: no attribute. ENOTSUP: a filesystem without extended
        // attributes, where nothing can be ours either.
        return errno == ERANGE ? FileState::Unrecognised : FileState::Unmanaged;
    }

    const std::string_view state(value, static_cast<size_t>(size));
    if (state == "online-only") {
        return FileState::OnlineOnly;
    }
    if (state == "hydrating") {
        return FileState::Hydrating;
    }
    if (state == "hydrated") {
        return FileState::Hydrated;
    }
    return FileState::Unrecognised;
}

UploadState readUploadState(const QString &path)
{
    const QByteArray native = QFile::encodeName(path);
    // The longest value is "uploading"; anything that does not fit is not
    // one this plugin knows.
    char value[16];
    const ssize_t size = ::lgetxattr(native.constData(), SyncAttribute, value, sizeof value);
    if (size < 0) {
        return UploadState::None;
    }
    const std::string_view state(value, static_cast<size_t>(size));
    if (state == "pending") {
        return UploadState::Pending;
    }
    if (state == "uploading") {
        return UploadState::Uploading;
    }
    if (state == "blocked") {
        return UploadState::Blocked;
    }
    return UploadState::None;
}

bool hasRootMark(const QString &dir)
{
    const QByteArray native = QFile::encodeName(dir);
    return ::lgetxattr(native.constData(), RootAttribute, nullptr, 0) >= 0;
}

bool hasPinMark(const QString &path)
{
    const QByteArray native = QFile::encodeName(path);
    return ::lgetxattr(native.constData(), PinAttribute, nullptr, 0) >= 0;
}

std::optional<QString> findRoot(const QString &dir, const RootMarkReader &hasMark)
{
    for (QString current = dir; !current.isEmpty(); current = parentDirectory(current)) {
        if (hasMark(current)) {
            return current;
        }
    }
    return std::nullopt;
}

QString physicalDirectory(const QString &dir)
{
    constexpr int MaxLinks = 40; // Linux's own limit when it resolves a path
    if (!dir.startsWith(QLatin1Char('/'))) {
        return {};
    }
    QStringList resolved; // physical components, none of them a link
    QStringList pending = dir.split(QLatin1Char('/'), Qt::SkipEmptyParts);
    int links = 0;
    while (!pending.isEmpty()) {
        const QString part = pending.takeFirst();
        if (part == QLatin1String(".")) {
            continue;
        }
        if (part == QLatin1String("..")) {
            if (!resolved.isEmpty()) {
                resolved.removeLast();
            }
            continue;
        }
        const QByteArray candidate = QFile::encodeName(QLatin1Char('/') + (resolved + QStringList{part}).join(QLatin1Char('/')));
        struct stat info {
        };
        if (::lstat(candidate.constData(), &info) != 0) {
            return {};
        }
        if (!S_ISLNK(info.st_mode)) {
            resolved.append(part);
            continue;
        }
        if (++links > MaxLinks) {
            return {};
        }
        char target[PATH_MAX];
        const ssize_t length = ::readlink(candidate.constData(), target, sizeof target);
        if (length <= 0 || length == static_cast<ssize_t>(sizeof target)) {
            return {};
        }
        const QString link = QFile::decodeName(QByteArray(target, length));
        if (link.startsWith(QLatin1Char('/'))) {
            resolved.clear();
        }
        pending = link.split(QLatin1Char('/'), Qt::SkipEmptyParts) + pending;
    }
    return QLatin1Char('/') + resolved.join(QLatin1Char('/'));
}

std::optional<QString> rootOf(const QString &dir, const RootMarkReader &hasMark)
{
    const QString physical = physicalDirectory(dir);
    if (physical.isEmpty()) {
        return std::nullopt;
    }
    return findRoot(physical, hasMark);
}

Emblem emblemFor(FileState state, bool pinned)
{
    switch (state) {
    case FileState::OnlineOnly:
        // The sweep queues a pinned online-only file for hydration; until
        // that finishes it looks exactly like a file already downloading.
        return pinned ? Emblem::Syncing : Emblem::Cloud;
    case FileState::Hydrating:
        return Emblem::Syncing;
    case FileState::Hydrated:
        return pinned ? Emblem::CheckFilled : Emblem::CheckOutline;
    case FileState::Unmanaged:
    case FileState::Unrecognised:
    case FileState::NotAFile:
        break;
    }
    return Emblem::None;
}

QStringList overlayNames(Emblem emblem)
{
    // Dolphin accepts absolute Qt resource paths through QIcon::fromTheme().
    // The overlay plugin embeds all five badges.
    switch (emblem) {
    case Emblem::Cloud:
        return {QStringLiteral(":/konedrive/overlays/online-only.svg")};
    case Emblem::Syncing:
        return {QStringLiteral(":/konedrive/overlays/syncing.svg")};
    case Emblem::CheckOutline:
        return {QStringLiteral(":/konedrive/overlays/locally-available.svg")};
    case Emblem::CheckFilled:
        return {QStringLiteral(":/konedrive/overlays/kept-on-device.svg")};
    case Emblem::Error:
        return {QStringLiteral(":/konedrive/overlays/upload-blocked.svg")};
    case Emblem::None:
        break;
    }
    return {};
}

namespace
{
QString withoutTrailingSlashes(const QString &path)
{
    QString result = path;
    while (result.size() > 1 && result.endsWith(QLatin1Char('/'))) {
        result.chop(1);
    }
    return result;
}
} // namespace

QString parentDirectory(const QString &path)
{
    const QString trimmed = withoutTrailingSlashes(path);
    const qsizetype slash = trimmed.lastIndexOf(QLatin1Char('/'));
    if (slash < 0 || trimmed == QLatin1String("/")) {
        return {};
    }
    if (slash == 0) {
        return QStringLiteral("/");
    }
    return trimmed.left(slash);
}

QString fileName(const QString &path)
{
    const QString trimmed = withoutTrailingSlashes(path);
    if (trimmed == QLatin1String("/")) {
        return {};
    }
    return trimmed.mid(trimmed.lastIndexOf(QLatin1Char('/')) + 1);
}

QString joinPath(const QString &dir, const QString &name)
{
    return dir.endsWith(QLatin1Char('/')) ? QString(dir + name) : QString(dir + QLatin1Char('/') + name);
}

bool isDirectory(const QString &path)
{
    const QByteArray native = QFile::encodeName(path);
    struct stat info {
    };
    return ::lstat(native.constData(), &info) == 0 && S_ISDIR(info.st_mode);
}

Emblem emblemForItem(FileState state, bool isDir, bool pinned, UploadState upload)
{
    switch (upload) {
    case UploadState::Pending:
    case UploadState::Uploading:
        return Emblem::Syncing;
    case UploadState::Blocked:
        return Emblem::Error;
    case UploadState::None:
        break;
    }
    if (isDir) {
        return pinned ? Emblem::CheckFilled : Emblem::None;
    }
    return emblemFor(state, pinned);
}

namespace
{
std::optional<Emblem> readFolderEmblem(const QString &path)
{
    const QByteArray native = QFile::encodeName(path);
    char value[16];
    const ssize_t size = ::lgetxattr(native.constData(), FolderStateAttribute, value, sizeof value);
    if (size < 0) {
        return std::nullopt;
    }
    const std::string_view state(value, static_cast<size_t>(size));
    if (state == "blocked") {
        return Emblem::Error;
    }
    if (state == "syncing") {
        return Emblem::Syncing;
    }
    if (state == "kept") {
        return Emblem::CheckFilled;
    }
    if (state == "hydrated") {
        return Emblem::CheckOutline;
    }
    if (state == "online-only") {
        return Emblem::Cloud;
    }
    return std::nullopt;
}
} // namespace

Emblem itemEmblem(const QString &path, const PinMarkReader &hasPin)
{
    const bool isDir = isDirectory(path);
    if (isDir) {
        if (const auto emblem = readFolderEmblem(path)) {
            return *emblem;
        }
    }
    // With no folder state (an older daemon, or an unmounted folder), keep
    // using the individual item's marks.
    // An item with changes waiting to be uploaded needs nothing else read.
    const UploadState upload = readUploadState(path);
    if (upload != UploadState::None) {
        return emblemForItem(FileState::NotAFile, false, false, upload);
    }
    return emblemForItem(isDir ? FileState::NotAFile : readFileState(path), isDir, hasPin(path));
}

bool anyInSyncFolder(const QStringList &paths, const RootMarkReader &hasRoot)
{
    // A root is looked up once per directory, for the duration of this call
    // only: a selection is usually many items of one folder.
    QHash<QString, bool> known;
    for (const QString &path : paths) {
        // An account's folder itself counts: it is asked about too.
        const QString dir = isDirectory(path) ? path : parentDirectory(path);
        if (dir.isEmpty()) {
            continue;
        }
        auto found = known.find(dir);
        if (found == known.end()) {
            found = known.insert(dir, rootOf(dir, hasRoot).has_value());
        }
        if (found.value()) {
            return true;
        }
    }
    return false;
}

} // namespace konedrive
