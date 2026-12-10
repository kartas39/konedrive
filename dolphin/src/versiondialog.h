#pragma once

#include "syncclient.h"

#include <QDialog>

class QLabel;
class QPushButton;
class QTreeWidget;

namespace konedrive
{

class VersionDialog : public QDialog
{
public:
    VersionDialog(SyncClient &client, const QString &path, QWidget *parent);
    const QString &path() const { return m_path; }

private:
    void load(const QString &notice = {});
    void updateRestoreButton();
    void confirmRestore();
    void restore(const QString &versionId);

    SyncClient &m_client;
    QString m_path;
    FileHistory m_history;
    QLabel *m_status;
    QTreeWidget *m_versions;
    QPushButton *m_restore;
    QPushButton *m_reload;
    QPushButton *m_clearHold;
};

} // namespace konedrive
