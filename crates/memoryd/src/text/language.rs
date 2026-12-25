use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use rust_stemmers::{Algorithm, Stemmer};
use serde::{Deserialize, Serialize};

/// A language with a stemmer and a list of stop words, or [every one of them](Self::Automatic).
///
/// Text in other languages can be stored and searched too, without inflected forms being matched. Written as its
/// ISO 639-1 code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    /// No language, but the choice to have every text in the one it is written in, which is told by its words. Stands alone
    /// in a list of languages. The default of a store. Written as `auto`.
    #[serde(rename = "auto")]
    Automatic,
}

impl Language {
    /// Every supported language, without [`Automatic`](Self::Automatic).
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

    /// The ISO 639-1 code, or `auto`.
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
            Self::Automatic => "auto",
        }
    }

    /// The name in English.
    pub fn name(self) -> &'static str {
        match self {
            Self::Danish => "Danish",
            Self::Dutch => "Dutch",
            Self::English => "English",
            Self::French => "French",
            Self::German => "German",
            Self::Italian => "Italian",
            Self::Norwegian => "Norwegian",
            Self::Portuguese => "Portuguese",
            Self::Spanish => "Spanish",
            Self::Swedish => "Swedish",
            Self::Automatic => "Automatic",
        }
    }

    /// The language with this ISO 639-1 code, or [`Automatic`](Self::Automatic) for `auto`.
    pub fn from_code(code: &str) -> Option<Self> {
        let mut all = Self::ALL.into_iter().chain([Self::Automatic]);
        all.find(|language| language.code() == code)
    }

    /// Whether compounds are written as one word.
    pub(crate) fn joins_words(self) -> bool {
        matches!(
            self,
            Self::Danish | Self::Dutch | Self::German | Self::Norwegian | Self::Swedish
        )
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
            Self::Automatic => return Cow::Borrowed(word),
        };
        Stemmer::create(algorithm).stem(word)
    }

    pub(super) fn is_stop_word(self, word: &str) -> bool {
        /// For every stop word, the languages that have it, one bit for each.
        static STOP_WORDS: LazyLock<HashMap<&str, u16>> = LazyLock::new(|| {
            let mut all = HashMap::new();
            for language in Language::ALL {
                for word in language.stop_words() {
                    *all.entry(word).or_default() |= language.bit();
                }
            }
            all
        });
        STOP_WORDS
            .get(word)
            .is_some_and(|languages| languages & self.bit() != 0)
    }

    fn bit(self) -> u16 {
        1 << self as u16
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
            Self::Automatic => "",
        };
        names.split_ascii_whitespace()
    }

    /// Folded, like the words they are compared with. Apostrophes split words, so `don't` is covered by `don` and `t`.
    pub(super) fn stop_words(self) -> impl Iterator<Item = &'static str> {
        let words = match self {
            Self::Danish => {
                "af aldrig alene alle allerede alligevel alt altid anden andet andre at bare begge blev blive \
                 bliver bor burde da de dem den denne der deres derfor derfra deri dermed det dette dig din dine \
                 disse dit dog du efter ej eller en end endnu enhver ens er et fa faet fik flere fleste for \
                 foran fordi forrige fra gjorde gjort gor gore ham han hans har havde have hej hele hen hende \
                 hendes her hun hvad hvem hver hvilke hvilken hvilket hvis hvor hvordan hvorfor hvornar i igen \
                 ikke ind indtil ingen intet ja jeg jer jeres jo kan kom kommer kunne lidt ma man mange med \
                 meget mellem men mens mere mest mig min mindre mine mit mod mon nar ned nej nogen noget nogle \
                 nok nu og ogsa om omkring op os over overalt pa sa sadan samme sammen se selv selvom ser siden \
                 sig sin sine sit skal skulle som stadig synes til tit ud uden udover under undtagen vaere \
                 vaeret var ved vi vil ville vor vore vores"
            }
            Self::Dutch => {
                "aan af al alle alleen alles als altijd ander andere anders bent bij binnen boven buiten daar \
                 daarom dan dat de der deze die dit doe doen doet door dus een eens elk elke en enige enkele er \
                 ergens etc even ga gaan gaat ge gedaan geen gehad geweest geworden had hadden heb hebben hebt \
                 heeft heel hem hen her het hier hij hoe hoeveel hun iedere iemand iets ik in is ja je jij jou \
                 jouw jullie kan kon konden kun kunnen kunt maar mag me meer men met mij mijn moest moet moeten \
                 mogen na naar nee niemand niet niets nog nooit nu of om omdat onder ons onze ook op over per \
                 samen sinds steeds te tegen terwijl toch toen tot totdat tussen u uit uw van vanaf veel voor \
                 waar waarom waarvoor wanneer waren was wat we weinig wel welk welke werd werden wie wij wil \
                 willen wilt word worden wordt zal ze zelf zich zij zijn zo zoals zonder zou zouden zullen"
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
                "a afin ai aie ainsi alors apres as assez au aucun aucune aura aurait aussi autre autres aux \
                 avaient avais avait avant avec avez avoir avons ayant beaucoup bien c ca car ce ceci cela celle \
                 celles celui ces cet cette ceux chaque chez ci combien comme comment contre d dans de deja \
                 depuis derriere des dois doit doivent donc dont du durant elle elles en encore entre es est et \
                 etaient etais etait etant etes etre eu eux faire faisons fait faites faudrait faut fois \
                 font furent hors ici il ils j jamais je jusqu jusque l la laquelle le lequel les lesquelles \
                 lesquels leur leurs lors lorsque lui m ma mais me meme memes mes mien moi moins mon n ne ni non \
                 nos notre nous on ont ou par parce parfois pas pendant peu peut peuvent peux plus plusieurs \
                 plutot pour pourquoi pourra pourrait pouvez pouvoir pouvons pres puis puisque qu quand que quel \
                 quelle quelles quelque quelques quels qui quoi s sa sans se sera serait seront ses seul si sien \
                 soi soient sois soit sommes son sont sous souvent suis sur t ta tandis tant te tel telle telles \
                 tels tes toi ton toujours tous tout toute toutes tres trop tu un une vers veut veux voici voila \
                 vos votre voudrais voulez vouloir vous vu y"
            }
            Self::German => {
                "ab aber alle allem allen aller alles als also am an andere anderem anderen anderer anderes ans \
                 auch auf aufs aus ausser bei beim bereits bevor bin bis bisher bist bzw da dabei dadurch dafur \
                 dagegen daher damals damit danach dann daran darauf daraus darf darfst darin daruber darum \
                 darunter das dass davon davor dazu dein deine deinem deinen deiner deines dem den denen denn \
                 dennoch der deren des deshalb dessen dich die dies diese diesem diesen dieser dieses dir doch \
                 dort drauf du durch durfen durfte durften eben ein eine einem einen einer eines einige einigem \
                 einigen einiger einiges einmal er es etwa etwas euch euer eure eurem euren eurer fur furs ganz \
                 ganze ganzen gar geben gegen gehabt gerade gern gewesen geworden gib gibt hab habe haben habt \
                 hast hat hatte hatten hattest her hier hin hinter ich ihm ihn ihnen ihr ihre ihrem ihren ihrer \
                 ihres im immer in indem ins irgend irgendwann irgendwas irgendwo ist ja je jede jedem jeden \
                 jeder jedes jedoch jemand jemandem jemanden jene jenem jenen jener jenes jetzt kann kannst kein \
                 keine keinem keinen keiner keines konnen konnt konnte konnten konntest lasse lassen lasst ma \
                 mal man manche manchem manchen mancher manches mehr mein meine meinem meinen meiner meines mich \
                 mir mit mochte mochten mochtest mogen muss mussen musst musste mussten nach nachdem neben nein \
                 nicht nichts nie niemand noch nun nur ob obwohl oder oft ohne schon sehr sei seid sein seine \
                 seinem seinen seiner seines seit selber selbst sich sie sind so sobald sofern solche solchem \
                 solchen solcher solches soll sollen sollst sollte sollten sondern sonst sowie statt trotz uber \
                 ubers um und uns unser unsere unserem unseren unserer unseres unter viel viele vielen vieler \
                 vieles vielleicht vom von vor wahrend wann war waren warst warum was weder wegen weil weit \
                 welch welche welchem welchen welcher welches wem wen wenig wenige weniger wenn wer werde werden \
                 werdet weshalb wessen wie wieder wieso wieviel wieviele will willst wir wird wirst wo wobei \
                 wodurch wofur woher wohin wohl wollen wollt wollte wollten womit woran worauf woraus worin \
                 woruber worum wovon wozu wurde wurden wurdest zu zum zur zwar zwischen"
            }
            Self::Italian => {
                "a abbia abbiamo abbiano ad ai al alcune alcuni alla alle allo allora altra altre altri altro \
                 anche ancora avere avete aveva avevano avuto c che chi ci cio circa coi col come con contro \
                 cosa cosi cui d da dagli dai dal dall dalla dalle dallo de degli dei del dell della delle dello \
                 dentro deve devo devono di dopo dove dovrebbe durante e ed era erano essere fa fai fanno fare \
                 fatto fino fra fu fuori gia gli ha hai hanno ho i il in infatti io l la le lei li lo loro lui \
                 ma mai me meno mentre mi mia mie miei mio molta molte molti molto ne negli nei nel nell nella \
                 nelle nello nessun nessuna nessuno niente no noi non nostra nostre nostri nostro nulla o ogni \
                 oppure ora per perche pero piu poca poche pochi poco poi possiamo posso possono prima proprio \
                 puo qual qualche qualcosa qualcuno quale quali quando quanta quante quanti quanto quella quelle \
                 quelli quello questa queste questi questo qui quindi sara saranno se sei sempre senza si sia \
                 siamo siano siete sono sopra sotto sta stai stanno stata state stati stato sto su sua sue sugli \
                 sui sul sull sulla sulle suo suoi tale tali tanto te ti tra tu tua tue tuo tuoi tutta tutte \
                 tutti tutto un una uno va vi voi vostra vostre vostri vostro vuoi vuole"
            }
            Self::Norwegian => {
                "alle allerede alt altsa andre annen annet at av bade bare ble bli blir blitt bor bort bruke \
                 burde da de deg dem den denne der dere deres derfor det dette din dine disse ditt du eg eller \
                 en enda enn er et etter fa fatt fikk flere fleste for foran fordi forst fra gjennom gjor gjorde \
                 gjore gjort ha hadde ham han hans har hele henne hennes her hos hun hva hvem hver hvilke \
                 hvilken hvilket hvis hvor hvordan hvorfor i igjen ikke ingen inn innen intet ja jeg jo kan \
                 kanskje kom kommer kunne litt ma man mange med meg meget mellom men mens mer mest min mindre \
                 mine mitt mot na nar ned nei noe noen nok og ogsa om opp oss over pa rundt sa samme sammen seg \
                 selv ser siden sin sine sist sitt skal skulle slik som ta til tilbake under ut uten vaere vaert \
                 var vare vart ved vi via vil ville"
            }
            Self::Portuguese => {
                "a acima agora ai ainda alem algo alguem algum alguma algumas alguns ali ambos antes ao aos \
                 apenas apos aquela aquelas aquele aqueles aqui aquilo as assim ate atras bem cada com como \
                 contra cuja cujas cujo cujos da daquele das de dela delas dele deles demais depois desde dessa \
                 desse desta deste deve devem do dos durante e ela elas ele eles em enquanto entao entre era \
                 eram essa essas esse esses esta estao estar estas estava estavam este estes esteve estive estou \
                 eu faz fazem fazer feito foi foram ha hoje isso isto ja lhe lhes mais mas me menos mesma mesmas \
                 mesmo mesmos meu meus minha minhas muita muitas muito muitos na nada nao naquele nas nem nenhum \
                 nenhuma nessa nesse nesta neste ninguem no nos nossa nossas nosso nossos num numa nunca o onde \
                 os ou outra outras outro outros para pela pelas pelo pelos pode podem poder por porem porque \
                 pouca poucas pouco poucos pra quais qual qualquer quando quanta quantas quanto quantos que quem \
                 quer quero se seja sejam sem sempre sendo ser sera serao seu seus si sido so sob sobre sou sua \
                 suas tal tambem tampouco tanta tantas tanto tantos tao te tem temos tenha tenho ter teu teus \
                 teve ti tinha tinham toda todas todo todos tu tua tuas tudo um uma umas uns vai vao voce voces \
                 vos vou"
            }
            Self::Spanish => {
                "a acerca ademas ahi ahora al algo alguien algun alguna algunas alguno algunos alla alli ambos \
                 ante antes apenas aquel aquella aquellas aquello aquellos aqui asi aun aunque bajo bastante \
                 bien cada casi como con conmigo contigo contra cual cuales cualquier cuando cuanta cuantas \
                 cuanto cuantos cuya cuyas cuyo cuyos da de debe deben debo del demas demasiado dentro desde \
                 despues donde dos durante e el ella ellas ello ellos en encima entonces entre era eran eras \
                 eres es esa esas ese eso esos esta estaba estaban estado estais estamos estan estar estas este \
                 esto estos estoy fue fuera fueron fui ha haber habia habian habra hace hacen hacer hacia hago \
                 han has hasta hay haya he hemos hizo hoy incluso ir jamas junto la las le les lo los luego mas \
                 me menos mi mia mias mientras mio mios mis misma mismas mismo mismos mucha muchas mucho muchos \
                 muy nada nadie ni ningun ninguna ninguno no nos nosotras nosotros nuestra nuestras nuestro \
                 nuestros nunca o os otra otras otro otros para pero poca pocas poco pocos podemos poder podria \
                 por porque pude pudo pueda puede pueden puedo pues que quien quienes quiere quiero quiza quizas \
                 se sea sean segun ser sera seran si sido siempre siendo sin sino sobre sois sola solo somos son \
                 soy su sus suya suyas suyo suyos tal tales tambien tampoco tan tanta tantas tanto te tendra \
                 tenemos tener tengo tenia ti tiene tienen toda todas todavia todo todos tras tu tus tuya tuyo u \
                 un una unas uno unos usted ustedes va vamos van vez voy vuestra vuestro y ya yo"
            }
            Self::Swedish => {
                "alla allt alltid allting alltsa andra annan annat att av bade bara blev bli blir blivit bor \
                 borde bort da dar darfor de dem den denna deras dess dessa det detta dig din dina dit ditt du \
                 efter eftersom ej eller en endast enligt er era ert ett fa fick fler flera foljande for fore \
                 forst fran gar gjorde gjort gor gora ha hade han hans har harifran helt henne hennes hit hon \
                 honom hos hur i icke igen in inga ingen inget innan inne inom inte ja jag ju kan kanske kom \
                 kommer kunde kunna lite man manga maste med medan mellan men mer mera mest mig min mina mindre \
                 mitt mot mycket nagon nagot nagra nar nara ned nej ner ni nog nu och ocksa om omkring oss over \
                 pa redan runt sa sadan samma sedan sig sin sina sist sitt sjalv ska skall skulle som till tills \
                 trots under upp ur ut utan utanfor vad var vara varfor varit varje vars vart vem vems vi via \
                 vid vilka vilken vilket vill ville visst"
            }
            Self::Automatic => "",
        };
        words.split_ascii_whitespace()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::fold::fold;

    #[test]
    fn stop_words_are_folded() {
        for language in Language::ALL {
            for word in language.stop_words() {
                assert_eq!(fold(word), word, "{language:?}");
            }
        }
    }

    #[test]
    fn codes_match_the_serialized_form() {
        for language in Language::ALL.into_iter().chain([Language::Automatic]) {
            assert_eq!(serde_json::to_value(language).unwrap(), language.code());
            assert_eq!(Language::from_code(language.code()), Some(language));
            assert_eq!(language.name(), format!("{language:?}"));
        }
    }
}
