import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.konedrive.app

/// An app registration of the user's own in Microsoft Entra: its Application (client) ID and
/// its Directory (tenant) ID, checked by the daemon's rules as they are typed. For adding a
/// OneDrive with it (`item` null), or for changing the registration of the OneDrive `item`
/// (an AccountItem), which opens with what it has, or with what its last change asked for
/// until a change goes through. What is typed for an add stays while the window runs. Sign
/// In… closes the dialog and says what was asked for; the opener signs in with it.
Kirigami.PromptDialog {
    id: dialog

    /// Sign In… was pressed with these, trimmed.
    signal signInRequested(string clientId, string tenant)

    /// Whether the dialog changes the registration of a OneDrive, rather than adding one.
    property bool forChange: false
    /// The OneDrive whose registration a change is for, set as the dialog opens; null for an
    /// add, and once that OneDrive is gone.
    property QtObject item: null

    readonly property string clientId: clientIdField.text.trim()
    readonly property string tenant: tenantField.text.trim()
    /// The tenant as the daemon keeps it: empty for common.
    readonly property string storedTenant: tenant.toLowerCase() === "common" ? "" : tenant
    readonly property string clientIdProblem: Accounts.clientIdProblem(clientId)
    readonly property string tenantProblem: {
        const problem = Accounts.tenantProblem(tenant);
        if (problem.length > 0) {
            return problem;
        }
        // Only a change can leave the client ID empty: KOneDrive's own.
        if (forChange && clientId.length === 0 && storedTenant.length > 0) {
            return i18n("KOneDrive's own app registration takes no Directory (tenant) ID.");
        }
        return "";
    }
    readonly property bool ready: {
        if (clientIdProblem.length > 0 || tenantProblem.length > 0) {
            return false;
        }
        if (!forChange) {
            return clientId.length > 0;
        }
        return item !== null && (clientId !== item.account.clientId || storedTenant !== item.account.tenant);
    }

    function signIn() {
        if (ready) {
            close();
            signInRequested(clientId, tenant);
        }
    }

    title: forChange ? i18nc("@title:window", "Change App Registration") : i18nc("@title:window", "Add OneDrive with Own Application")
    subtitle: forChange
        ? i18n("Sign in again with another app registration, to this same OneDrive: its folder, its files and its changes not yet uploaded stay as they are. Leave the Application (client) ID empty to go back to KOneDrive's own.")
        : i18n("Sign in with an app registration of your own in Microsoft Entra, for example one your organization made. This OneDrive keeps it until you change it on its OneDrive Settings page; your other OneDrives are not affected.")
    standardButtons: Kirigami.Dialog.NoButton
    preferredWidth: Kirigami.Units.gridUnit * 28
    onAboutToShow: {
        if (forChange) {
            item = Current.item;
            const shown = item ? item.account.registrationToEdit() : ["", ""];
            clientIdField.text = shown[0];
            tenantField.text = shown[1];
        }
    }
    onOpened: clientIdField.forceActiveFocus()

    // Another OneDrive shown, or this one gone: not the question asked.
    Connections {
        target: Current
        enabled: dialog.forChange
        function onChanged() {
            dialog.close();
        }
    }

    ColumnLayout {
        spacing: Kirigami.Units.smallSpacing

        QQC2.Label {
            text: i18nc("@label:textbox", "Application (client) ID")
        }
        QQC2.TextField {
            id: clientIdField
            objectName: "clientIdField"
            Layout.fillWidth: true
            placeholderText: dialog.forChange ? i18n("Empty: KOneDrive's own app registration") : "00000000-0000-0000-0000-000000000000"
            onAccepted: dialog.signIn()
        }
        QQC2.Label {
            Layout.fillWidth: true
            visible: text.length > 0
            text: dialog.clientIdProblem
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            color: Kirigami.Theme.negativeTextColor
        }
        QQC2.Label {
            Layout.topMargin: Kirigami.Units.largeSpacing
            text: i18nc("@label:textbox", "Directory (tenant) ID")
        }
        QQC2.TextField {
            id: tenantField
            objectName: "tenantField"
            Layout.fillWidth: true
            placeholderText: i18n("Empty: any organization and personal accounts")
            onAccepted: dialog.signIn()
        }
        QQC2.Label {
            Layout.fillWidth: true
            visible: text.length > 0
            text: dialog.tenantProblem
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            color: Kirigami.Theme.negativeTextColor
        }
        QQC2.Label {
            Layout.fillWidth: true
            text: i18n("Your organization's tenant ID or domain for an app made for one organization; organizations for one made for work or school accounts only; consumers for one made for personal accounts only.")
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.7
        }
        QQC2.Label {
            Layout.fillWidth: true
            Layout.topMargin: Kirigami.Units.largeSpacing
            text: i18n("Microsoft asks for your email in the browser.")
            wrapMode: Text.Wrap
        }
    }

    customFooterActions: [
        Kirigami.Action {
            objectName: "appRegistrationSignIn"
            text: i18nc("@action:button", "Sign In…")
            icon.name: "go-next"
            enabled: dialog.ready
            onTriggered: dialog.signIn()
        },
        Kirigami.Action {
            text: i18nc("@action:button", "Cancel")
            icon.name: "dialog-cancel"
            onTriggered: dialog.close()
        }
    ]
}
