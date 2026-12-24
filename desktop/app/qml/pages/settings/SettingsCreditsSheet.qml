// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// TRADEMARKS.md as the app carries it: whose logos it shows, their
// sources and terms, and the credits some of them ask for.
Sheet {
    id: creditsSheet
    cardWidth: 760
    Column {
        width: parent.width
        spacing: 12
        Txt { width: parent.width; text: qsTr("Logos and credits"); role: "headline"; wrapMode: Text.WordWrap }
        // Reads the file as it is. Set once made: a source set while the
        // item is being made is read before its text can be read back.
        TextEdit {
            id: creditsFile
            visible: false
            textFormat: TextEdit.PlainText
            Component.onCompleted: textDocument.source = "qrc:/docs/TRADEMARKS.md"
        }
        // Drawn as Markdown, so its tables read as tables. Markdown draws
        // links in a fixed blue, unreadable on a dark sheet, and leaves some
        // bare addresses as plain text: every address becomes a link in the
        // accent before the text is parsed.
        Text {
            function linked(markdown, color) {
                const address = /\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)|<(https?:\/\/[^>\s]+)>|\b(https?:\/\/[^\s|<>`]+)|\b([\w.+-]+@[\w-]+(?:\.[\w-]+)+)/g
                const anchor = (href, shown) => `<a href="${href}" style="color:${color}">${shown}</a>`
                const link = (whole, name, named, angled, bare, email) => {
                    if (named !== undefined)
                        return anchor(named, name)
                    if (angled !== undefined)
                        return anchor(angled, angled)
                    if (email !== undefined)
                        return anchor(`mailto:${email}`, email)
                    let url = bare
                    while (/[.,;:!?]$/.test(url) || (url.endsWith(")") && url.split(")").length > url.split("(").length))
                        url = url.slice(0, -1)
                    return anchor(url, url) + bare.slice(url.length)
                }
                return markdown.split("`").map((part, i) => i % 2 ? part : part.replace(address, link)).join("`")
            }
            width: parent.width
            textFormat: Text.MarkdownText
            text: linked(creditsFile.text, Theme.accent)
            wrapMode: Text.Wrap
            color: Theme.surfaceContent
            font.family: Theme.fontUi
            font.pixelSize: Theme.typography.bodySmall.size
            onLinkActivated: (link) => Qt.openUrlExternally(link)
            HoverHandler { cursorShape: parent.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor }
        }
        Row {
            anchors.right: parent.right
            Button { variant: "text"; text: qsTr("Close"); onClicked: creditsSheet.close() }
        }
    }
}
