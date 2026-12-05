//! Lee el contenido ya descifrado de una exportación de Proton Pass (`data.json`) y lo convierte en
//! credenciales de la bóveda.
//!
//! El archivo es de otro programa: los campos que no se usan se ignoran, los que faltan se toman
//! como vacíos y nada de lo que traiga se evalúa. Solo entran los inicios de sesión activos con
//! contraseña o passkey; lo demás se cuenta por motivo y se le muestra a la persona.
//!
//! Cada sitio distinto de un acceso da una credencial, y cada passkey otra, con el sitio que dice la
//! propia passkey. El usuario es el nombre de usuario o, si está
//! vacío, el correo. Los campos propios de texto van a las notas; los ocultos no, porque las notas
//! se muestran sin volver a pedir la clave maestra.
//!
//! El contenido de otro tipo (tarjeta, identidad...) puede traer campos con el mismo nombre y otra
//! forma. [`Text`] y [`List`] toman como vacío lo que no es texto o lista, sin el `untagged` de
//! serde, que dejaría copias de las contraseñas sin borrar en su memoria intermedia.

use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    marker::PhantomData,
};

use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use tn_pages::{SecretText, VaultSkipCount, VaultSkipReason};
use tn_vault::{
    ConfigTotp, Credencial, Passkey, base64, csv::FILAS_MAXIMO, origen_importado, passkey_proton,
    rp_cubre,
};
use zeroize::Zeroizing;

use crate::vault_flow::count_skip;

/// Lo leído del archivo.
pub struct Imported {
    /// Credenciales válidas, en el orden del archivo.
    pub credentials: Vec<Credencial>,
    /// Lo que no entró, por motivo.
    pub skipped: Vec<VaultSkipCount>,
    /// Sitios de passkeys que venían en un acceso sin ninguna dirección de ese sitio.
    pub foreign: HashSet<String>,
}

/// Elemento activo (no está en la papelera).
const STATE_TRASHED: i64 = 2;
/// Modos de dirección de Proton que no son una dirección o que dicen «nunca aquí»: nunca (2),
/// patrón (4) y expresión regular (5).
const MODES_WITHOUT_URL: [i64; 3] = [2, 4, 5];

/// Texto, o vacío si el campo es otra cosa.
#[derive(Default)]
struct Text(Option<SecretText>);

impl Text {
    fn raw(&self) -> &str {
        self.0.as_ref().map_or("", |t| t.expose())
    }

    fn trimmed(&self) -> &str {
        self.raw().trim()
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(TextVisitor)
    }
}

/// Lista, o vacía si el campo es otra cosa.
struct List<T>(Vec<T>);

impl<T> Default for List<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ListVisitor(PhantomData))
    }
}

struct TextVisitor;
struct ListVisitor<T>(PhantomData<T>);

/// Lo que no es texto ni lista vale por el vacío; un mapa se recorre para dejar atrás su contenido.
macro_rules! anything_else_is_empty {
    ($lt:lifetime) => {
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("un valor")
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_map<A: MapAccess<$lt>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(Self::Value::default())
        }
    };
}

impl<'de> Visitor<'de> for TextVisitor {
    type Value = Text;

    anything_else_is_empty!('de);

    fn visit_str<E>(self, v: &str) -> Result<Text, E> {
        Ok(Text(Some(SecretText::new(v))))
    }

    fn visit_string<E>(self, v: String) -> Result<Text, E> {
        Ok(Text(Some(SecretText::new(v))))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Text, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Text::default())
    }
}

impl<'de, T: Deserialize<'de>> Visitor<'de> for ListVisitor<T> {
    type Value = List<T>;

    anything_else_is_empty!('de);

    fn visit_str<E>(self, _: &str) -> Result<List<T>, E> {
        Ok(List::default())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<List<T>, A::Error> {
        let mut list = Vec::new();
        while let Some(value) = seq.next_element()? {
            list.push(value);
        }
        Ok(List(list))
    }
}

#[derive(Deserialize)]
struct Export {
    vaults: BTreeMap<String, ExportedVault>,
}

#[derive(Deserialize)]
struct ExportedVault {
    #[serde(default)]
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    data: ItemData,
    #[serde(default)]
    state: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemData {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    metadata: Metadata,
    #[serde(default)]
    content: Login,
    #[serde(default)]
    extra_fields: List<ExtraField>,
}

#[derive(Default, Deserialize)]
struct Metadata {
    #[serde(default)]
    name: Text,
    #[serde(default)]
    note: Text,
}

/// Solo lo de un inicio de sesión; en los demás tipos todo queda vacío.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Login {
    #[serde(default)]
    item_email: Text,
    #[serde(default)]
    item_username: Text,
    /// Antes de la versión 1.18 de Proton Pass.
    #[serde(default)]
    username: Text,
    #[serde(default)]
    password: Text,
    #[serde(default)]
    urls: List<Text>,
    #[serde(default)]
    autofill_urls: List<AutofillUrl>,
    #[serde(default)]
    totp_uri: Text,
    #[serde(default)]
    passkeys: List<ProtonPasskey>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProtonPasskey {
    #[serde(default)]
    content: Text,
    /// Segundos desde 1970.
    #[serde(default)]
    create_time: Option<i64>,
}

impl ProtonPasskey {
    fn read(&self) -> Option<Passkey> {
        let content = base64::decodificar(self.content.trimmed())?;
        let created = u64::try_from(self.create_time.unwrap_or(0)).unwrap_or(0);
        passkey_proton::leer(&content, created).ok()
    }
}

#[derive(Deserialize)]
struct AutofillUrl {
    #[serde(default)]
    url: Text,
    #[serde(default)]
    mode: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtraField {
    #[serde(default)]
    field_name: Text,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    data: ExtraData,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtraData {
    #[serde(default)]
    content: Text,
    #[serde(default)]
    totp_uri: Text,
}

/// Lee el `data.json`. `None` si no es una exportación de Proton Pass o trae demasiados elementos.
pub fn read(json: &[u8]) -> Option<Imported> {
    let export: Export = serde_json::from_slice(json).ok()?;
    let mut out = Imported {
        credentials: Vec::new(),
        skipped: Vec::new(),
        foreign: HashSet::new(),
    };
    for item in export.vaults.into_values().flat_map(|v| v.items) {
        match convert(item, &mut out) {
            Ok(credentials) => out.credentials.extend(credentials),
            Err(reason) => count_skip(&mut out.skipped, reason),
        }
        if out.credentials.len() > FILAS_MAXIMO {
            return None;
        }
    }
    Some(out)
}

fn convert(item: Item, out: &mut Imported) -> Result<Vec<Credencial>, VaultSkipReason> {
    let skipped = &mut out.skipped;
    if item.data.kind != "login" {
        return Err(VaultSkipReason::OtherKind);
    }
    if item.state == Some(STATE_TRASHED) {
        return Err(VaultSkipReason::Trashed);
    }
    let login = item.data.content;
    let passkeys: Vec<Passkey> = (login.passkeys.0.iter())
        .filter_map(ProtonPasskey::read)
        .collect();
    let lost_passkey = passkeys.len() < login.passkeys.0.len();
    // La contraseña va tal cual: un espacio al final puede ser parte de ella.
    let password = login.password.raw();
    let sites = if password.is_empty() {
        Err(if lost_passkey {
            VaultSkipReason::Passkey
        } else {
            VaultSkipReason::NoPassword
        })
    } else {
        origins(&login)
    };
    let origins = match sites {
        Ok(origins) => origins,
        Err(reason) if passkeys.is_empty() => return Err(reason),
        // La contraseña no tiene dónde ir, pero sus passkeys sí.
        Err(reason) => {
            if !password.is_empty() {
                count_skip(skipped, reason);
            }
            Vec::new()
        }
    };

    let email = login.item_email.trimmed();
    let user = [
        login.item_username.trimmed(),
        login.username.trimmed(),
        email,
    ]
    .into_iter()
    .find(|u| !u.is_empty())
    .unwrap_or("");
    let note = item.data.metadata.note.trimmed();
    // Capacidad de sobra: sin reasignaciones que dejen copias sueltas.
    let room: usize = item
        .data
        .extra_fields
        .0
        .iter()
        .map(|f| f.field_name.raw().len() + f.data.content.raw().len() + 3)
        .sum();
    let mut notes = Zeroizing::new(String::with_capacity(note.len() + email.len() + room + 16));
    notes.push_str(note);
    if !email.is_empty() && email != user {
        add_line(&mut notes, "Correo", email);
    }
    let mut totp = Zeroizing::new(login.totp_uri.trimmed().to_owned());
    for field in &item.data.extra_fields.0 {
        match field.kind.as_deref() {
            Some("text") => {
                let value = field.data.content.trimmed();
                if !value.is_empty() {
                    add_line(&mut notes, field.field_name.trimmed(), value);
                }
            }
            Some("totp") if totp.is_empty() => {
                totp = Zeroizing::new(field.data.totp_uri.trimmed().to_owned());
            }
            _ => count_skip(skipped, VaultSkipReason::HiddenField),
        }
    }
    let totp = Some(totp).filter(|t| !t.is_empty());
    let good_totp = totp
        .as_ref()
        .is_none_or(|t| ConfigTotp::desde_texto(t.as_str()).is_ok());

    let title = item.data.metadata.name.trimmed();
    let mut credentials: Vec<Credencial> = origins
        .into_iter()
        .map(|origin| Credencial {
            origen: Zeroizing::new(origin),
            usuario: Zeroizing::new(user.to_owned()),
            contrasena: Zeroizing::new(password.to_owned()),
            titulo: Zeroizing::new(title.to_owned()),
            notas: notes.clone(),
            totp: totp.clone().filter(|_| good_totp),
            proveedor: None,
            passkey: None,
        })
        .collect();
    let hosts: Vec<String> = if passkeys.is_empty() {
        Vec::new()
    } else {
        hosts_of(&login)
    };
    for passkey in passkeys {
        // El sitio lo dice la passkey: si no va con su acceso, la persona tiene que saberlo.
        if !hosts.iter().any(|host| rp_cubre(passkey.rp_id(), host)) {
            out.foreign.insert(passkey.rp_id().to_owned());
        }
        let account = [passkey.usuario(), passkey.nombre(), user]
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or("");
        // Sin contraseña, lo demás del acceso va con su primera passkey.
        let alone = credentials.is_empty();
        credentials.push(Credencial {
            origen: Zeroizing::new(passkey.origen()),
            usuario: Zeroizing::new(account.to_owned()),
            titulo: Zeroizing::new(title.to_owned()),
            notas: if alone {
                notes.clone()
            } else {
                Zeroizing::default()
            },
            totp: totp.clone().filter(|_| good_totp && alone),
            passkey: Some(passkey),
            ..Credencial::default()
        });
    }
    if credentials.iter().any(|c| c.a_bytes().is_err()) {
        return Err(VaultSkipReason::FieldTooLong);
    }
    if !good_totp {
        count_skip(skipped, VaultSkipReason::InvalidTotp);
    }
    if lost_passkey {
        count_skip(skipped, VaultSkipReason::Passkey);
    }
    Ok(credentials)
}

/// Sitios distintos del acceso. `autofillUrls` manda si trae algo; `urls` es la lista vieja.
/// Servidores de las direcciones de un acceso.
fn hosts_of(login: &Login) -> Vec<String> {
    (origins(login).unwrap_or_default().iter())
        .filter_map(|origin| {
            let rest = origin.split_once("://")?.1;
            Some(rest.split(':').next()?.to_owned())
        })
        .collect()
}

fn origins(login: &Login) -> Result<Vec<String>, VaultSkipReason> {
    let urls: Vec<&str> = if login.autofill_urls.0.is_empty() {
        login.urls.0.iter().map(Text::trimmed).collect()
    } else {
        login
            .autofill_urls
            .0
            .iter()
            .filter(|u| !MODES_WITHOUT_URL.contains(&u.mode.unwrap_or(0)))
            .map(|u| u.url.trimmed())
            .collect()
    };
    let mut out: Vec<String> = Vec::new();
    for url in urls.iter().filter(|u| !u.is_empty()) {
        if let Some(origin) = origen_importado(url)
            && !out.contains(&origin)
        {
            out.push(origin);
        }
    }
    if !out.is_empty() {
        Ok(out)
    } else if urls.iter().all(|u| u.is_empty()) {
        Err(VaultSkipReason::NoUrl)
    } else {
        Err(VaultSkipReason::InvalidOrigin)
    }
}

fn add_line(notes: &mut Zeroizing<String>, name: &str, value: &str) {
    if !notes.is_empty() {
        notes.push('\n');
    }
    if !name.is_empty() {
        notes.push_str(name);
        notes.push_str(": ");
    }
    notes.push_str(value);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(items: &str) -> String {
        format!(
            r#"{{"encrypted":true,"userId":"u","version":"1.33.0","vaults":{{"v1":{{"name":"Personal","items":[{items}]}}}}}}"#
        )
    }

    fn login(content: &str, rest: &str) -> String {
        format!(
            r#"{{"itemId":"1","shareId":"v1","folderId":null,"data":{{"metadata":{{"name":"Sitio","note":"nota mía","itemUuid":"a"}},"type":"login","content":{{{content}}}{rest}}},"state":1,"aliasEmail":null}}"#
        )
    }

    fn one(content: &str, rest: &str) -> Imported {
        read(vault(&login(content, rest)).as_bytes()).unwrap()
    }

    fn reasons(i: &Imported) -> Vec<(VaultSkipReason, u32)> {
        i.skipped.iter().map(|s| (s.motivo, s.cantidad)).collect()
    }

    #[test]
    fn an_email_only_login_keeps_its_user_and_code() {
        let i = one(
            r#""itemEmail":"ana@ejemplo.test","itemUsername":"","password":" cláve ","totpUri":"otpauth://totp/x?secret=JBSWY3DPEHPK3PXP","passkeys":[],"urls":["https://uno.prueba.test/login"],"autofillUrls":[{"url":"https://uno.prueba.test/login","mode":0}]"#,
            "",
        );
        let c = &i.credentials[0];
        assert_eq!(i.credentials.len(), 1);
        assert_eq!(c.usuario.as_str(), "ana@ejemplo.test");
        assert_eq!(c.contrasena.as_str(), " cláve ");
        assert_eq!(c.origen.as_str(), "https://uno.prueba.test");
        assert_eq!(c.titulo.as_str(), "Sitio");
        assert_eq!(c.notas.as_str(), "nota mía");
        assert!(c.totp.is_some());
        assert!(i.skipped.is_empty());
    }

    #[test]
    fn several_urls_give_one_credential_per_site() {
        let i = one(
            r#""itemEmail":"a@b.test","itemUsername":"ana","password":"x","urls":[],"autofillUrls":[{"url":"https://dos.test/a","mode":0},{"url":"https://dos.test/b","mode":3},{"url":"https://tres.test/","mode":6},{"url":"https://nunca.test/","mode":2},{"url":".*","mode":5}]"#,
            r#","extraFields":[{"fieldName":"PIN","type":"text","data":{"content":"1234"}},{"fieldName":"Oculto","type":"hidden","data":{"content":"SECRETO"}},{"fieldName":"2FA","type":"totp","data":{"totpUri":"JBSWY3DPEHPK3PXP"}}]"#,
        );
        let origins: Vec<&str> = i.credentials.iter().map(|c| c.origen.as_str()).collect();
        assert_eq!(origins, ["https://dos.test", "https://tres.test"]);
        assert_eq!(i.credentials[0].usuario.as_str(), "ana");
        assert_eq!(
            i.credentials[1].notas.as_str(),
            "nota mía\nCorreo: a@b.test\nPIN: 1234"
        );
        assert!(i.credentials[0].totp.is_some());
        assert_eq!(reasons(&i), [(VaultSkipReason::HiddenField, 1)]);
    }

    #[test]
    fn exports_before_1_18_use_the_old_user_and_urls() {
        let i = one(
            r#""username":"beto","password":"x","urls":["https://cuatro.test"],"totpUri":"","passkeys":[]"#,
            "",
        );
        assert_eq!(i.credentials[0].usuario.as_str(), "beto");
        assert_eq!(i.credentials[0].origen.as_str(), "https://cuatro.test");
    }

    /// Passkey inventada con el formato de la exportación: P-256, `pass.test`.
    const PASSKEY: &str = "gtkBY9wBk8yGzNkDa2V5zIPM2QNrdHnMgszZAXTM2QZhc3NpZ27M2QFjzNkDRUMyzNkDa2lkzNwAAMzZ\
        A3BhcsyUzJLMgszZAXTM2QNpbnTM2QFjzP/MgszZAXTM2QF4zNkBYwHMksyCzNkBdMzZA2ludMzZAWPM\
        /syCzNkBdMzZAXjM2QFjzNwAIMzMzKrMzMyqzMzMqszMzKrMzMyqzMzMqszMzKrMzMyqzMzMqszMzKrM\
        zMyqzMzMqszMzKrMzMyqzMzMqszMzKrMzMyqzMzMqszMzKrMzMyqzMzMqszMzKrMzMyqzMzMqszMzKrM\
        zMyqzMzMqszMzKrMzMyqzMzMqszMzKrMzMyqzJLMgszZAXTM2QNpbnTM2QFjzP3MgszZAXTM2QF4zNkB\
        Y8zcACDMzMy7zMzMu8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzM\
        u8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzMu8zMzLvMzMy7zMzM\
        u8zMzLvMzMy7zMzMu8ySzILM2QF0zNkDaW50zNkBY8z8zILM2QF0zNkBeMzZAWPM3AAgBQUFBQUFBQUF\
        BQUFBQUFBQUFBQUFBQUFBQUFBQUFBQXM2QNjaWTM3AAQCQkJCQkJCQkJCQkJCQkJCczZA3JpZMzZCXBh\
        c3MudGVzdMzZA3VoZMzcAAMBzMzMyAPM2QN1ZG7M2QpBbmEgUHJ1ZWJhzNkCdW7M2RBhbmFAZWplbXBs\
        by50ZXN02QF2AQ==";

    #[test]
    fn each_passkey_is_its_own_item_with_its_own_site() {
        let keys = format!(
            r#""passkeys":[{{"keyId":"k","content":"{PASSKEY}","createTime":1700000000}},{{"content":"AAAA"}}]"#
        );
        let i = one(
            &format!(r#""itemEmail":"a@b.test","password":"z","urls":["https://a.test"],{keys}"#),
            "",
        );
        assert_eq!(i.credentials.len(), 2);
        assert!(i.credentials[0].passkey.is_none());
        let key = &i.credentials[1];
        let passkey = key.passkey.as_ref().unwrap();
        assert_eq!(key.origen.as_str(), "https://pass.test");
        assert_eq!(key.usuario.as_str(), "ana@ejemplo.test");
        assert!(key.contrasena.is_empty() && key.notas.is_empty());
        assert_eq!(
            (passkey.rp_id(), passkey.creada()),
            ("pass.test", 1_700_000_000)
        );
        assert_eq!(reasons(&i), [(VaultSkipReason::Passkey, 1)]);
        // El acceso es de otro sitio: la passkey entra, pero queda señalada.
        assert!(i.foreign.contains("pass.test") && i.foreign.len() == 1);
        let own = format!(
            r#""itemEmail":"a","password":"z","urls":["https://entrar.pass.test/x"],"passkeys":[{{"content":"{PASSKEY}"}}]"#
        );
        assert!(one(&own, "").foreign.is_empty());

        // Sin contraseña ni sitio, la passkey entra igual y se queda con la nota y el código.
        let alone = format!(
            r#""itemEmail":"a@b.test","password":"","urls":[],"totpUri":"JBSWY3DPEHPK3PXP","passkeys":[{{"content":"{PASSKEY}"}}]"#
        );
        let i = one(&alone, "");
        assert_eq!(i.credentials.len(), 1);
        assert_eq!(i.credentials[0].notas.as_str(), "nota mía");
        assert!(i.credentials[0].totp.is_some() && i.credentials[0].passkey.is_some());
        assert!(i.skipped.is_empty());

        // Con contraseña y un sitio que no sirve: se dice, y la passkey entra.
        let bad = format!(
            r#""itemEmail":"a","password":"z","urls":["http://publico.prueba.test:8080/"],"passkeys":[{{"content":"{PASSKEY}"}}]"#
        );
        let i = one(&bad, "");
        assert_eq!(i.credentials.len(), 1);
        assert_eq!(reasons(&i), [(VaultSkipReason::InvalidOrigin, 1)]);
    }

    #[test]
    fn what_does_not_fit_is_counted_by_reason() {
        let items = [
            login(r#""itemUsername":"x","password":"y","urls":["https://a.test"]"#, "")
                .replace(r#""state":1"#, r#""state":2"#),
            r#"{"data":{"metadata":{"name":"N","note":"hola"},"type":"note","content":{}},"state":1}"#.to_owned(),
            // Una tarjeta con campos del mismo nombre y otra forma no tumba el archivo.
            r#"{"data":{"metadata":{"name":"T"},"type":"creditCard","content":{"password":7,"urls":"x"}},"state":1}"#.to_owned(),
            login(r#""itemEmail":"a","password":"","urls":["https://a.test"],"passkeys":[{"keyId":"k"}]"#, ""),
            login(r#""itemEmail":"a","password":"","urls":["https://a.test"]"#, ""),
            login(r#""itemEmail":"a","password":"z","urls":["http://publico.prueba.test:8080/"]"#, ""),
            login(r#""itemEmail":"a","password":"z","urls":[]"#, ""),
            login(&format!(r#""itemEmail":"{}","password":"z","urls":["https://a.test"]"#, "a".repeat(2000)), ""),
            login(r#""itemEmail":"a","password":"z","urls":["https://a.test"],"totpUri":"no es válido!","passkeys":[{}]"#, ""),
        ];
        let i = read(vault(&items.join(",")).as_bytes()).unwrap();
        assert_eq!(i.credentials.len(), 1);
        assert!(i.credentials[0].totp.is_none());
        use VaultSkipReason as R;
        assert_eq!(
            reasons(&i),
            [
                (R::Trashed, 1),
                (R::OtherKind, 2),
                (R::Passkey, 2),
                (R::NoPassword, 1),
                (R::InvalidOrigin, 1),
                (R::NoUrl, 1),
                (R::FieldTooLong, 1),
                (R::InvalidTotp, 1),
            ]
        );
    }

    #[test]
    fn other_files_are_rejected_without_panicking() {
        for json in [
            "",
            "{}",
            "[]",
            "null",
            r#"{"vaults":[]}"#,
            "name,url\n",
            "{\"vaults\":",
        ] {
            assert!(read(json.as_bytes()).is_none(), "{json}");
        }
        let empty = read(br#"{"vaults":{}}"#).unwrap();
        assert!(empty.credentials.is_empty() && empty.skipped.is_empty());
        let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
        assert!(read(deep.as_bytes()).is_none());
    }

    #[test]
    fn too_many_credentials_are_rejected() {
        let urls: Vec<String> = (0..=FILAS_MAXIMO)
            .map(|n| format!(r#""https://s{n}.test""#))
            .collect();
        let item = login(
            &format!(r#""password":"z","urls":[{}]"#, urls.join(",")),
            "",
        );
        assert!(read(vault(&item).as_bytes()).is_none());
    }
}
