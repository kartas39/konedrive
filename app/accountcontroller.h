#pragma once

#include <QDBusConnection>
#include <QDBusPendingCall>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariantMap>

#include <functional>
#include <optional>

class OrgKonedriveAccountInterface;
class QDBusServiceWatcher;

/// Presents one account's org.konedrive.Account (at /org/konedrive/Accounts/<id>)
/// to QML. Never blocks the GUI thread.
class AccountController : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool serviceAvailable READ serviceAvailable NOTIFY serviceAvailableChanged)
    Q_PROPERTY(QString path READ path CONSTANT)
    /// The last element of the path: 12 lowercase hex characters.
    Q_PROPERTY(QString id READ id CONSTANT)
    /// What people see and type; the id until the daemon has said.
    Q_PROPERTY(QString label READ label NOTIFY accountChanged)
    /// The mode the account runs in (Account.Mode): "read-only", or "read-write" while
    /// changes made on this computer are uploaded.
    Q_PROPERTY(QString mode READ mode NOTIFY accountChanged)
    /// The mode a switch under way goes to, empty when none is: from setMode() until the
    /// daemon has answered and its properties have been read again, and for "read-write"
    /// on while its sign-in waits in the browser (modeSignInPending).
    Q_PROPERTY(QString switchingTo READ switchingTo NOTIFY modeSwitchChanged)
    /// A switch to read-write waits for its sign-in, whose link is signInUrl: until Mode
    /// turns "read-write", LastError says why not, the account leaves "signed-in", or
    /// cancelModeSwitch(). Account says nothing while it waits.
    Q_PROPERTY(bool modeSignInPending READ modeSignInPending NOTIFY modeSwitchChanged)
    /// The account's app registration (Account.ClientId, Account.Tenant): its own client ID,
    /// empty for KOneDrive's; the tenant it signs in at, empty for common.
    Q_PROPERTY(QString clientId READ clientId NOTIFY accountChanged)
    Q_PROPERTY(QString tenant READ tenant NOTIFY accountChanged)
    /// A change of app registration waits for its sign-in, whose link is signInUrl: until
    /// ClientId and Tenant are no longer the ones it started from, LastError says why not, or
    /// cancelAppRegistrationChange(). The account's state does not change while it waits.
    Q_PROPERTY(bool appRegistrationSignInPending READ appRegistrationSignInPending NOTIFY appRegistrationChangeChanged)
    /// A change of app registration was asked for and has not ended: SetAppRegistration's
    /// answer is on its way, or its sign-in waits (appRegistrationSignInPending). The page
    /// starts no other sign-in of the account meanwhile.
    Q_PROPERTY(bool changingAppRegistration READ changingAppRegistration NOTIFY appRegistrationChangeChanged)
    /// The change under way is to an app registration of the user's own.
    Q_PROPERTY(bool changingToOwnRegistration READ changingToOwnRegistration NOTIFY appRegistrationChangeChanged)
    Q_PROPERTY(QString state READ state NOTIFY accountChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY accountChanged)
    /// The account keeps a wish for read-only (Account.ReadOnlyWanted): it is read-write
    /// still, sends what is unsent, and switches by itself when nothing is.
    /// setMode("read-only", true) switches at once; setMode("read-write") takes the wish back.
    Q_PROPERTY(bool switchingToReadOnly READ switchingToReadOnly NOTIFY accountChanged)
    /// While switchingToReadOnly: how many changes are still to send (Account.UnsentBeforeReadOnly).
    Q_PROPERTY(qulonglong unsentCount READ unsentCount NOTIFY accountChanged)
    Q_PROPERTY(QString displayName READ displayName NOTIFY accountChanged)
    Q_PROPERTY(QString email READ email NOTIFY accountChanged)
    Q_PROPERTY(qulonglong quotaUsed READ quotaUsed NOTIFY accountChanged)
    Q_PROPERTY(qulonglong quotaTotal READ quotaTotal NOTIFY accountChanged)
    Q_PROPERTY(QString signInUrl READ signInUrl NOTIFY signInUrlChanged)
    Q_PROPERTY(QString actionError READ actionError NOTIFY actionErrorChanged)

public:
    static const QString ServiceName;
    static const QString InterfaceName;

    explicit AccountController(const QString &path, QObject *parent = nullptr);
    AccountController(const QDBusConnection &bus, const QString &path, QObject *parent = nullptr);

    bool serviceAvailable() const { return m_serviceAvailable; }
    QString path() const { return m_path; }
    QString id() const { return m_id; }
    QString label() const { return m_label.isEmpty() ? m_id : m_label; }
    QString mode() const { return m_mode; }
    QString switchingTo() const { return m_switchingTo; }
    bool modeSignInPending() const { return m_switchingTo == QLatin1String("read-write") && !m_signInUrl.isEmpty(); }
    QString clientId() const { return m_clientId; }
    QString tenant() const { return m_tenant; }
    bool appRegistrationSignInPending() const { return m_changingRegistration && !m_signInUrl.isEmpty(); }
    bool changingAppRegistration() const { return m_changingRegistration; }
    bool changingToOwnRegistration() const { return m_changingRegistration && m_triedRegistration && !m_triedRegistration->first().isEmpty(); }
    QString state() const { return m_state; }
    QString lastError() const { return m_lastError; }
    bool switchingToReadOnly() const { return m_switchingToReadOnly; }
    qulonglong unsentCount() const { return m_unsentCount; }
    QString displayName() const { return m_displayName; }
    QString email() const { return m_email; }
    qulonglong quotaUsed() const { return m_quotaUsed; }
    qulonglong quotaTotal() const { return m_quotaTotal; }
    QString signInUrl() const { return m_signInUrl; }
    QString actionError() const { return m_actionError; }

    Q_INVOKABLE void retry();
    /// SetLabel; the daemon checks it (the rules AccountsModel::labelProblem states).
    Q_INVOKABLE void setLabel(const QString &label);
    Q_INVOKABLE void signIn();
    Q_INVOKABLE void cancelSignIn();
    Q_INVOKABLE void signOut();
    Q_INVOKABLE void refreshAccountInfo();
    Q_INVOKABLE void copySignInUrl();
    /// SetMode(mode, force). To read-write, the sign-in URL it answers is opened like
    /// signIn()'s, and the switch waits for it (modeSignInPending).
    Q_INVOKABLE void setMode(const QString &mode, bool force = false);
    /// Gives up a switch to read-write waiting for its sign-in (CancelSignIn).
    Q_INVOKABLE void cancelModeSwitch();
    /// SetAppRegistration(clientId, tenant), two empty strings for KOneDrive's own: the
    /// sign-in URL it answers is opened like signIn()'s, and the change waits for it
    /// (appRegistrationSignInPending). A refusal lands in actionError.
    Q_INVOKABLE void setAppRegistration(const QString &clientId, const QString &tenant);
    /// Gives up a change of app registration waiting for its sign-in (CancelSignIn).
    Q_INVOKABLE void cancelAppRegistrationChange();
    /// What the dialog that changes the app registration opens with: the client ID and the
    /// tenant the last change asked for, until a change goes through; the account's own
    /// otherwise.
    Q_INVOKABLE QStringList registrationToEdit() const;

    /// What the window says when SetMode(`mode`) was refused `errorName`, the daemon's
    /// `message` kept only where no plain words fit.
    static QString modeRefusalText(const QString &mode, const QString &errorName, const QString &message);

Q_SIGNALS:
    void serviceAvailableChanged();
    void accountChanged();
    void signInUrlChanged();
    void actionErrorChanged();
    void modeSwitchChanged();
    void appRegistrationChangeChanged();
    /// BeginSignIn returned the authorization URL; the UI opens it in the browser.
    void openUrlRequested(const QString &url);
    /// The user asked to sign out from this window (the Notifier stays quiet about it).
    void signOutRequested();

private Q_SLOTS:
    void onPropertiesChanged(const QString &interfaceName, const QVariantMap &changed, const QStringList &invalidated);

private:
    /// GetAll; `then` runs once its answer is applied.
    void fetchAll(std::function<void()> then = {});
    void applyProperties(const QVariantMap &properties);
    void setServiceAvailable(bool available);
    void endModeSwitch();
    void endAppRegistrationChange();
    void setActionError(const QString &message);
    void call(const QDBusPendingCall &pending, std::function<void(const QDBusPendingCall &)> onSuccess = {});

    QDBusConnection m_bus;
    QString m_path;
    QString m_id;
    OrgKonedriveAccountInterface *m_iface;
    QDBusServiceWatcher *m_watcher;
    bool m_serviceAvailable = false;
    QString m_label;
    QString m_mode = QStringLiteral("read-only");
    QString m_clientId;
    QString m_tenant;
    QString m_state = QStringLiteral("signed-out");
    QString m_lastError;
    bool m_switchingToReadOnly = false;
    qulonglong m_unsentCount = 0;
    QString m_displayName;
    QString m_email;
    qulonglong m_quotaUsed = 0;
    qulonglong m_quotaTotal = 0;
    QString m_signInUrl;
    QString m_actionError;
    QString m_switchingTo;
    /// Counts setMode() and cancelModeSwitch() calls: an answer to an older one is ignored.
    quint64 m_modeCall = 0;
    /// A change of app registration is under way: asked for, or waiting for the browser.
    bool m_changingRegistration = false;
    /// ClientId and Tenant when the change under way was asked for.
    QStringList m_registrationBefore;
    /// The client ID and the tenant the last change asked for, until a change goes through.
    std::optional<QStringList> m_triedRegistration;
    /// Counts setAppRegistration() and cancelAppRegistrationChange() calls, as m_modeCall.
    quint64 m_registrationCall = 0;
};
