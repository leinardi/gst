// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Translation with named placeholders: `gettext_f("{name} is free", &[("name", value)])`.
//!
//! The placeholders are part of the message, so a translator sees what each stands for and can move
//! it; `po/meson.build` gives xgettext the keywords of both functions.

/// `msgid` translated, with every `{name}` of `args` replaced by its value.
pub(crate) fn gettext_f(msgid: &str, args: &[(&str, &str)]) -> String {
    substitute(&gettextrs::gettext(msgid), args)
}

/// The singular or the plural form for `count`, translated, with every `{name}` of `args`
/// replaced by its value. The count itself is a placeholder like any other.
pub(crate) fn ngettext_f(msgid: &str, plural: &str, count: u64, args: &[(&str, &str)]) -> String {
    // gettext chooses the form from an unsigned long; a count beyond u32 takes the form of the
    // largest one, which is a plural in every language.
    let selector = u32::try_from(count).unwrap_or(u32::MAX);
    substitute(&gettextrs::ngettext(msgid, plural, selector), args)
}

/// `template` with each `{name}` that `args` names replaced, in one pass: a value is never
/// searched again, and a placeholder `args` does not name stays as it is.
fn substitute(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after.find('}').and_then(|close| {
            let name = &after[..close];
            args.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value, close))
        });
        if let Some((value, close)) = value {
            out.push_str(value);
            rest = &after[close + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_replaced_by_name_in_any_order() {
        assert_eq!(
            substitute("{b} then {a}", &[("a", "1"), ("b", "2")]),
            "2 then 1"
        );
    }

    #[test]
    fn a_value_is_not_searched_again() {
        assert_eq!(substitute("{a}", &[("a", "{b}"), ("b", "x")]), "{b}");
    }

    #[test]
    fn unknown_or_unclosed_placeholders_stay() {
        assert_eq!(substitute("{c} {a", &[("a", "1")]), "{c} {a");
        assert_eq!(substitute("100 %", &[]), "100 %");
    }

    #[test]
    fn untranslated_messages_come_back_as_written() {
        // Called through bindings, so xgettext does not extract the samples into the catalogue.
        let one = gettext_f;
        let counted = ngettext_f;
        assert_eq!(one("{n} left", &[("n", "3")]), "3 left");
        assert_eq!(counted("{n} step", "{n} steps", 1, &[("n", "1")]), "1 step");
        assert_eq!(
            counted("{n} step", "{n} steps", 2, &[("n", "2")]),
            "2 steps"
        );
    }
}
