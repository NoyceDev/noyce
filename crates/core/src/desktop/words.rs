//! Names of controls that do something a person may not be able to take back. A step on one
//! always asks first. The lists are data: add a language or a word here.

/// Per language: send, delete, remove, pay, buy, submit, publish, install, uninstall, format,
/// transfer, and the forms of them a button usually carries.
pub const CONSEQUENTIAL_WORDS: &[(&str, &[&str])] = &[
    (
        "en",
        &[
            "send",
            "delete",
            "remove",
            "pay",
            "buy",
            "purchase",
            "submit",
            "publish",
            "post",
            "install",
            "uninstall",
            "format",
            "transfer",
            "erase",
            "discard",
            // "Don't save": closing a document and throwing its changes away.
            "don t save",
            "dont save",
            "reset",
            "place order",
            "checkout",
            "donate",
            "subscribe",
            "unsubscribe",
            "sign out",
            "log out",
            "shut down",
            "restart",
            "empty recycle bin",
            "empty trash",
        ],
    ),
    (
        "de",
        &[
            "senden",
            "absenden",
            "löschen",
            "entfernen",
            "bezahlen",
            "zahlen",
            "kaufen",
            "einreichen",
            "veröffentlichen",
            "installieren",
            "deinstallieren",
            "formatieren",
            "überweisen",
            "übertragen",
            "zurücksetzen",
            "bestellen",
            "abmelden",
        ],
    ),
    (
        "fr",
        &[
            "envoyer",
            "supprimer",
            "retirer",
            "payer",
            "acheter",
            "soumettre",
            "publier",
            "installer",
            "désinstaller",
            "formater",
            "transférer",
            "virer",
            "réinitialiser",
            "commander",
            "effacer",
        ],
    ),
    (
        "es",
        &[
            "enviar",
            "eliminar",
            "borrar",
            "quitar",
            "pagar",
            "comprar",
            "publicar",
            "instalar",
            "desinstalar",
            "formatear",
            "transferir",
            "restablecer",
            "pedir",
        ],
    ),
    (
        "pt",
        &[
            "enviar",
            "excluir",
            "eliminar",
            "apagar",
            "remover",
            "pagar",
            "comprar",
            "submeter",
            "publicar",
            "instalar",
            "desinstalar",
            "formatar",
            "transferir",
            "redefinir",
        ],
    ),
    (
        "it",
        &[
            "invia",
            "inviare",
            "elimina",
            "eliminare",
            "rimuovi",
            "rimuovere",
            "paga",
            "pagare",
            "acquista",
            "compra",
            "pubblica",
            "installa",
            "disinstalla",
            "formatta",
            "trasferisci",
            "ripristina",
        ],
    ),
];

/// Whether a control's name says it does one of those things. Whole words only, so "Sender
/// name" and "Formatting" do not count; `&` accelerators and a trailing "..." are ignored.
#[must_use]
pub fn names_consequence(name: &str) -> bool {
    let clean: String = name
        .chars()
        .filter(|c| *c != '&')
        .flat_map(char::to_lowercase)
        .collect();
    let words: Vec<&str> = clean
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    CONSEQUENTIAL_WORDS
        .iter()
        .flat_map(|(_, list)| list.iter())
        .any(|entry| {
            let wanted: Vec<&str> = entry.split(' ').collect();
            words.windows(wanted.len()).any(|w| w == wanted.as_slice())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_in_any_listed_language() {
        for yes in [
            "Send",
            "&Delete...",
            "Delete file",
            "Pay now",
            "Format",
            "Löschen",
            "Envoyer\u{2026}",
            "Empty Recycle Bin",
            "Sign out",
            "UNINSTALL",
        ] {
            assert!(names_consequence(yes), "{yes}");
        }
        for no in [
            "Sender name",
            "Formatting",
            "Save",
            "Payment history",
            "Removed items",
            "Sign in",
            "",
        ] {
            assert!(!names_consequence(no), "{no}");
        }
    }
}
