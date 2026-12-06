use laravel::auth::{Authenticatable, MustVerifyEmail, RememberToken};
use laravel::hash::PasswordHash;
use laravel::mail::Address;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

#[model(table = "user")]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    #[default]
    #[auth(email_verified_at)]
    pub email_verified: bool,
    pub image: Option<String>,
    #[default]
    pub account_type: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
    pub erased_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: Option<PasswordHash>,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
}

impl User {
    pub fn is_org(&self) -> bool {
        self.account_type == "org"
    }

    pub fn is_erased(&self) -> bool {
        self.erased_at.is_some()
    }

    /// better-auth generated 32-character alphanumeric IDs; new users keep that shape.
    pub fn new_id() -> String {
        laravel::str::random(32)
    }
}

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email).with_name(&user.name)
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            id: User::new_id(),
            name: fake.name(),
            email: fake.unique().email(),
            email_verified: true,
            password: "password",
        })
    }

    pub fn org(self) -> Self {
        self.state(|user, _| user.account_type("org"))
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified(false))
    }
}
