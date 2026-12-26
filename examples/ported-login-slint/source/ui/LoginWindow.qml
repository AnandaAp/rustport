import QtQuick 2.15
import QtQuick.Controls 2.15
import QtQuick.Layouts 1.15

ApplicationWindow {
    id: loginWindow
    width: 480
    height: 540
    visible: true
    title: "Station Kiosk Sign In"

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 24
        spacing: 14

        Label {
            text: "Station Kiosk Sign In"
            font.pixelSize: 22
            font.bold: true
        }

        TextField {
            id: operatorField
            placeholderText: "Operator Badge ID"
            Layout.fillWidth: true
        }

        TextField {
            id: pinField
            placeholderText: "6-digit PIN"
            echoMode: TextInput.Password
            Layout.fillWidth: true
        }

        ComboBox {
            id: baySelector
            model: ["Bay A - Assembly", "Bay B - QA Lab", "Bay C - Dispatch"]
            Layout.fillWidth: true
        }

        CheckBox {
            id: rememberStation
            text: "Keep operator session active during shift"
            checked: true
        }

        RowLayout {
            spacing: 12
            Button {
                text: "Sign In"
                highlighted: true
            }
            Button {
                text: "Tap NFC Badge"
            }
            Button {
                text: "Lock Terminal"
            }
        }
    }
}
