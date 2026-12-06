use laravel::testing::prelude::*;

#[laravel::test]
async fn the_landing_page_renders(app: Application) {
    app.get("/").await.assert_inertia().component("Landing");
}
