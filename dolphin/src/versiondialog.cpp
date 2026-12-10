#include "versiondialog.h"

#include "filestate.h"

#include <KLocalizedString>

#include <QDateTime>
#include <QDialogButtonBox>
#include <QHeaderView>
#include <QLabel>
#include <QLocale>
#include <QMessageBox>
#include <QPushButton>
#include <QTreeWidget>
#include <QVBoxLayout>

namespace konedrive
{

VersionDialog::VersionDialog(SyncClient &client, const QString &path, QWidget *parent)
    : QDialog(parent)
    , m_client(client)
    , m_path(path)
    , m_status(new QLabel(this))
    , m_versions(new QTreeWidget(this))
{
    setAttribute(Qt::WA_DeleteOnClose);
    setObjectName(QStringLiteral("konedrive_version_dialog"));
    setWindowTitle(i18nc("@title:window", "Version History — %1", fileName(path)));
    resize(620, 340);
    m_status->setTextFormat(Qt::PlainText);
    m_status->setWordWrap(true);
    m_versions->setObjectName(QStringLiteral("konedrive_versions"));
    m_versions->setHeaderLabels({i18nc("@title:column", "Version"), i18nc("@title:column", "Modified"), i18nc("@title:column", "Modified by"), i18nc("@title:column", "Size")});
    m_versions->setRootIsDecorated(false);
    m_versions->setAlternatingRowColors(true);
    m_versions->header()->setSectionResizeMode(QHeaderView::ResizeToContents);
    m_versions->header()->setSectionResizeMode(2, QHeaderView::Stretch);
    m_versions->header()->setStretchLastSection(false);

    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Close, this);
    m_restore = buttons->addButton(i18nc("@action:button", "Restore"), QDialogButtonBox::ActionRole);
    m_restore->setObjectName(QStringLiteral("konedrive_restore_version"));
    m_reload = buttons->addButton(i18nc("@action:button", "Reload"), QDialogButtonBox::ActionRole);
    m_clearHold = buttons->addButton(i18nc("@action:button", "Clear Restore Hold"), QDialogButtonBox::ActionRole);
    m_clearHold->setObjectName(QStringLiteral("konedrive_clear_restore_hold"));
    connect(m_clearHold, &QPushButton::clicked, this, [this] {
        auto *question = new QMessageBox(QMessageBox::Question,
                                         i18nc("@title:window", "Clear Restore Hold"),
                                         i18nc("@info", "This accepts the reviewed OneDrive state. If OneDrive did not confirm the restore, it may still complete later."),
                                         QMessageBox::Yes | QMessageBox::Cancel, this);
        question->setTextFormat(Qt::PlainText);
        question->setAttribute(Qt::WA_DeleteOnClose);
        question->setDefaultButton(QMessageBox::Cancel);
        question->button(QMessageBox::Yes)->setText(i18nc("@action:button", "Clear Restore Hold"));
        connect(question, &QMessageBox::finished, this, [this](int answer) {
            if (answer != QMessageBox::Yes) {
                return;
            }
            m_reload->setEnabled(false);
            updateRestoreButton();
            m_client.clearRestoreHold(m_path, m_history, this, [this](const QString &error) {
                load(error.isEmpty() ? i18nc("@info", "Sync will resume after a fresh listing reconciles the OneDrive change.") : error);
            });
        });
        question->open();
    });
    connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::close);
    connect(m_reload, &QPushButton::clicked, this, [this] { load(); });
    connect(m_restore, &QPushButton::clicked, this, &VersionDialog::confirmRestore);
    connect(m_versions, &QTreeWidget::itemSelectionChanged, this, &VersionDialog::updateRestoreButton);

    auto *layout = new QVBoxLayout(this);
    layout->addWidget(m_status);
    layout->addWidget(m_versions);
    layout->addWidget(buttons);
    load();
}

void VersionDialog::load(const QString &notice)
{
    m_history = {};
    m_versions->clear();
    m_reload->setEnabled(false);
    updateRestoreButton();
    m_status->setText(notice.isEmpty() ? i18nc("@info", "Loading version history…") : notice);
    m_client.askVersions(m_path, this, [this, notice](const FileHistory &history, const QString &error) {
        m_reload->setEnabled(true);
        if (!error.isEmpty()) {
            const QString message = i18nc("@info", "Could not load version history. %1", error);
            m_status->setText(notice.isEmpty() ? message : notice + QLatin1Char('\n') + message);
            return;
        }
        m_history = history;
        const QLocale locale;
        for (const FileVersion &version : history.versions) {
            const QDateTime modified = QDateTime::fromString(version.modifiedAt, Qt::ISODate);
            const auto time = modified.isValid() ? locale.toString(modified.toLocalTime(), QLocale::ShortFormat) : version.modifiedAt;
            const auto size = version.size >= 0 ? locale.formattedDataSize(version.size) : QString();
            new QTreeWidgetItem(m_versions, {version.id, time, version.modifiedBy, size});
        }
        const QString detail = history.versions.isEmpty() && history.restoreBlocked.isEmpty()
            ? i18nc("@info", "OneDrive has no versions to show for this file.") : history.restoreBlocked;
        m_status->setText(notice.isEmpty() ? detail : (detail.isEmpty() ? notice : notice + QLatin1Char('\n') + detail));
        m_status->setVisible(!m_status->text().isEmpty());
        updateRestoreButton();
    });
    m_status->show();
}

void VersionDialog::updateRestoreButton()
{
    m_clearHold->setVisible(!m_history.restoreHold.isEmpty());
    m_clearHold->setEnabled(m_reload->isEnabled());
    m_restore->setEnabled(m_reload->isEnabled() && !m_history.etag.isEmpty() && m_history.restoreBlocked.isEmpty() && !m_versions->selectedItems().isEmpty());
}

void VersionDialog::confirmRestore()
{
    const auto selected = m_versions->selectedItems();
    if (!m_restore->isEnabled() || selected.isEmpty()) {
        return;
    }
    const QString id = selected.first()->text(0);
    auto *question = new QMessageBox(QMessageBox::Question,
                                     i18nc("@title:window", "Restore OneDrive Version"),
                                     i18nc("@info", "Make version %1 of “%2” current in OneDrive? The current version will stay in history.", id, fileName(m_path)),
                                     QMessageBox::Yes | QMessageBox::Cancel, this);
    question->setTextFormat(Qt::PlainText);
    question->setAttribute(Qt::WA_DeleteOnClose);
    question->setDefaultButton(QMessageBox::Cancel);
    question->button(QMessageBox::Yes)->setText(i18nc("@action:button", "Restore"));
    connect(question, &QMessageBox::finished, this, [this, id](int answer) {
        if (answer == QMessageBox::Yes) {
            restore(id);
        }
    });
    question->open();
}

void VersionDialog::restore(const QString &versionId)
{
    m_reload->setEnabled(false);
    updateRestoreButton();
    m_status->setText(i18nc("@info", "Restoring version %1 in OneDrive…", versionId));
    m_status->show();
    m_client.restoreVersion(m_path, m_history, versionId, this, [this, versionId](const QString &error) {
        if (error.isEmpty()) {
            load(i18nc("@info", "Restored version %1 in OneDrive. The local file will update through sync.", versionId));
        } else {
            m_history.etag.clear();
            m_reload->setEnabled(true);
            m_status->setText(i18nc("@info", "Could not confirm the requested restore. %1", error));
        }
    });
}

} // namespace konedrive
