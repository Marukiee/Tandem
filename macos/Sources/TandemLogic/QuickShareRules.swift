import Foundation

/// What Quick Share may offer to open. The kind of a text is declared by the sender, so the text itself is checked: a link from a
/// stranger that opens `file:`, `smb:` or the scheme of some app would act on this Mac with one click.
public enum QuickShareRules {
    public static func openableLink(_ text: String) -> URL? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: trimmed), let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
              url.host?.isEmpty == false
        else { return nil }
        return url
    }
}
