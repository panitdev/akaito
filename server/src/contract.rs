use serde::{Deserialize, Deserializer, Serialize, de};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub actor_id: String,
}

#[derive(Debug, Serialize)]
pub struct Session {
    pub identity_id: pyratite::IdentityId,
    pub name: String,
    pub workspaces: Vec<Workspace>,
}

#[derive(Debug)]
pub struct CreateWorkspace {
    pub name: String,
}

impl<'de> Deserialize<'de> for CreateWorkspace {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        // A normal Serde struct also accepts positional arrays. An untagged
        // struct variant requires an object and still checks duplicate fields.
        #[derive(Deserialize)]
        #[serde(untagged, deny_unknown_fields)]
        enum Body {
            Object { name: String },
        }

        let Body::Object { name } = Body::deserialize(input)?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 120 || name.contains(char::is_control) {
            return Err(de::Error::custom("invalid_workspace_name"));
        }
        Ok(Self {
            name: name.to_owned(),
        })
    }
}
