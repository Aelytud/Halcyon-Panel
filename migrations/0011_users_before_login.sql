-- People from the directory of the identity provider are known before their first sign-in.
ALTER TABLE users ALTER COLUMN last_login_at DROP NOT NULL;
ALTER TABLE users ALTER COLUMN last_login_at DROP DEFAULT;
