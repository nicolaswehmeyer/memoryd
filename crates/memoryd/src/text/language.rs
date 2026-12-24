use std::borrow::Cow;

use rust_stemmers::{Algorithm, Stemmer};
use serde::{Deserialize, Serialize};

/// A language with a stemmer and a list of stop words.
///
/// Text in other languages can be stored and searched too, without inflected forms being matched. Written as its
/// ISO 639-1 code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Language {
    /// Danish.
    #[serde(rename = "da")]
    Danish,
    /// Dutch.
    #[serde(rename = "nl")]
    Dutch,
    /// English.
    #[serde(rename = "en")]
    English,
    /// French.
    #[serde(rename = "fr")]
    French,
    /// German.
    #[serde(rename = "de")]
    German,
    /// Italian.
    #[serde(rename = "it")]
    Italian,
    /// Norwegian (Bokmål).
    #[serde(rename = "no")]
    Norwegian,
    /// Portuguese.
    #[serde(rename = "pt")]
    Portuguese,
    /// Spanish.
    #[serde(rename = "es")]
    Spanish,
    /// Swedish.
    #[serde(rename = "sv")]
    Swedish,
}

impl Language {
    /// Every supported language.
    pub const ALL: [Self; 10] = [
        Self::Danish,
        Self::Dutch,
        Self::English,
        Self::French,
        Self::German,
        Self::Italian,
        Self::Norwegian,
        Self::Portuguese,
        Self::Spanish,
        Self::Swedish,
    ];

    /// The ISO 639-1 code.
    pub fn code(self) -> &'static str {
        match self {
            Self::Danish => "da",
            Self::Dutch => "nl",
            Self::English => "en",
            Self::French => "fr",
            Self::German => "de",
            Self::Italian => "it",
            Self::Norwegian => "no",
            Self::Portuguese => "pt",
            Self::Spanish => "es",
            Self::Swedish => "sv",
        }
    }

    /// The language with this ISO 639-1 code.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    pub(super) fn stem(self, word: &str) -> Cow<'_, str> {
        let algorithm = match self {
            Self::Danish => Algorithm::Danish,
            Self::Dutch => Algorithm::Dutch,
            Self::English => Algorithm::English,
            Self::French => Algorithm::French,
            Self::German => Algorithm::German,
            Self::Italian => Algorithm::Italian,
            Self::Norwegian => Algorithm::Norwegian,
            Self::Portuguese => Algorithm::Portuguese,
            Self::Spanish => Algorithm::Spanish,
            Self::Swedish => Algorithm::Swedish,
        };
        Stemmer::create(algorithm).stem(word)
    }

    pub(super) fn is_stop_word(self, word: &str) -> bool {
        self.stop_words()
            .split_ascii_whitespace()
            .any(|stop| stop == word)
    }

    /// The names of the months, folded, from January on.
    pub(super) fn months(self) -> impl Iterator<Item = &'static str> {
        let names = match self {
            Self::Danish => {
                "januar februar marts april maj juni juli august september oktober november december"
            }
            Self::Dutch => {
                "januari februari maart april mei juni juli augustus september oktober november december"
            }
            Self::English => {
                "january february march april may june july august september october november december"
            }
            Self::French => {
                "janvier fevrier mars avril mai juin juillet aout septembre octobre novembre decembre"
            }
            Self::German => {
                "januar februar marz april mai juni juli august september oktober november dezember"
            }
            Self::Italian => {
                "gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre"
            }
            Self::Norwegian => {
                "januar februar mars april mai juni juli august september oktober november desember"
            }
            Self::Portuguese => {
                "janeiro fevereiro marco abril maio junho julho agosto setembro outubro novembro dezembro"
            }
            Self::Spanish => {
                "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre"
            }
            Self::Swedish => {
                "januari februari mars april maj juni juli augusti september oktober november december"
            }
        };
        names.split_ascii_whitespace()
    }

    /// Folded, like the words they are compared with. Apostrophes split words, so `don't` is covered by `don` and `t`.
    fn stop_words(self) -> &'static str {
        match self {
            Self::Danish => {
                "af alle at blev bliver da de dem den denne der deres det dette dig din disse du efter eller en end er \
                 et for fra ham han hans har havde have hende her hun hvad hvem hvilken hvis hvor hvordan hvornar i \
                 ikke ind jeg kan man med men mig min mit ned nogle nu og om op os over pa sig sin skal som til ud \
                 under var ved vi vil vores"
            }
            Self::Dutch => {
                "aan al als bij dan dat de der deze die dit doen door dus een en er ge had heb hebben heeft hem het \
                 hier hij hoe hun ik in is ja je kan kon maar me meer men met mij mijn na naar niet nog nu of om omdat \
                 ons ook op over te tegen toch toen tot u uit van veel voor waar waarom wanneer was wat we welke werd \
                 wie wij wil worden wordt zal ze zich zij zijn zo zonder"
            }
            Self::English => {
                "a about after again all am an and any are as at be been before being both but by can could d did do \
                 does doing don down during each few for from further had has have having he her here hers him his how \
                 i if in into is isn it its just ll m me more most my no nor not now of off on once only or other our \
                 out over own re s same she should so some such t than that the their them then there these they this \
                 those through to too under until up us ve very was we were what when where which while who whom whose \
                 why will with would you your"
            }
            Self::French => {
                "a ai as au aux avait avec avoir c ce ces cet cette comment d dans de des donc du elle elles en est et \
                 etaient etait etre eu il ils j je l la le les leur leurs lui m ma mais me meme mes moi mon n ne nos \
                 notre nous on ont ou par pas plus pour pourquoi qu quand que quel quelle qui s sa sans se ses si son \
                 sont sur t ta te tes toi ton tu un une vos votre vous y"
            }
            Self::German => {
                "ab aber alle allem allen aller alles als also am an auch auf aus bei bin bis bist da damit dann das \
                 dass dein deine dem den denn der des dessen dich die dies diese diesem diesen dieser dieses dir doch \
                 dort du durch ein eine einem einen einer eines er es etwas euch euer fur gegen gewesen hab habe haben \
                 hat hatte hatten hier hin ich ihm ihn ihnen ihr ihre ihrem ihren ihrer im in ins ist ja jede jeder \
                 jedes kann kein keine konnen mein meine meinem meinen meiner mich mir mit muss nach nicht noch nun \
                 nur ob oder ohne sehr sein seine seinem seinen seiner sich sie sind so soll sondern um und uns unser \
                 unsere unter vom von vor wann war waren warum was weil welche welcher wem wen wenn wer werden wie wir \
                 wird wo wurde wurden zu zum zur"
            }
            Self::Italian => {
                "a ad ai al alla alle anche avere aveva c che chi ci come con cosa d da dal dalla de degli dei del \
                 della delle di dove e ed era essere fu gli ha hanno ho i il in io l la le lei li lo loro lui ma mi \
                 mia mio ne nel nella no noi non nostro o ogni per perche piu quale quando quanto quello questa questo \
                 se sei si sia sono su sua sul sulla suo te ti tu tuo un una uno vi voi"
            }
            Self::Norwegian => {
                "at av ble blir da de deg dem den denne der deres det dette din disse du eller en enn er et etter for \
                 fra ha hadde han hans har henne her hun hva hvem hvilken hvis hvor hvordan hvorfor i ikke inn jeg kan \
                 man med meg men min mitt na nar noe noen og om opp oss over pa seg sin skal som til ut var ved vi vil"
            }
            Self::Portuguese => {
                "a ao aos as com como da das de dela dele do dos e ela elas ele eles em entre era essa esse esta estao \
                 estava este eu foi foram ha isso isto ja lhe mais mas me mesmo meu minha muito na nao nas nem no nos \
                 nossa nosso num numa o os ou para pela pelo por porque qual quando que quem se sem ser seu so sua \
                 tambem tem ter teu tua um uma voce"
            }
            Self::Spanish => {
                "a al algo ante como con contra cual cuando de del desde donde durante e el ella ellas ellos en entre \
                 era eran es esa ese eso esta estaba este esto fue fueron ha habia han hasta hay la las le les lo los \
                 mas me mi mis mucho muy nada ni no nos nosotros o os otra otro para pero por porque que quien se ser \
                 si sin sobre son su sus tambien te tiene todo tu tus un una uno unos y ya yo"
            }
            Self::Swedish => {
                "alla allt att av bli blir blev da de dem den denna deras det detta dig din dit du efter eller en er \
                 ett fran for ha hade han hans har henne hon hur i icke ingen inom inte jag ju kan man med mellan men \
                 mig min mitt mot nar ni nu och om oss pa sa sin sitt som till under upp ut utan vad var varfor vem vi \
                 vid vilken"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::fold::fold;

    #[test]
    fn stop_words_are_folded() {
        for language in Language::ALL {
            for word in language.stop_words().split_ascii_whitespace() {
                assert_eq!(fold(word), word, "{language:?}");
            }
        }
    }

    #[test]
    fn codes_match_the_serialized_form() {
        for language in Language::ALL {
            assert_eq!(serde_json::to_value(language).unwrap(), language.code());
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
    }
}
