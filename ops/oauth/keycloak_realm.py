#!/usr/bin/env python3
"""Render a non-secret Keycloak realm for an EMPTY installation; never administer a live realm.
Use provider Admin Console or controlled IaC to register separately verified real Muse/Dot clients.
No users, project roles, admin privileges, tokens, private keys or permanent passwords are created.
"""
import argparse, json, re
from urllib.parse import urlsplit


def origin(s):
    u = urlsplit(s)
    if (
        u.scheme != "https"
        or not u.hostname
        or u.username
        or u.password
        or u.query
        or u.fragment
        or u.path not in ("", "/")
    ):
        raise ValueError("HTTPS origin expected")
    return s.rstrip("/")


def scope(name, resource=None):
    return {
        "name": name,
        "protocol": "openid-connect",
        "attributes": {
            "include.in.token.scope": "true",
            "display.on.consent.screen": "true",
        },
        "protocolMappers": (
            [
                {
                    "name": "stable-provider-subject",
                    "protocol": "openid-connect",
                    "protocolMapper": "oidc-sub-mapper",
                    "config": {
                        "access.token.claim": "true",
                        "introspection.token.claim": "true",
                    },
                },
                {
                    "name": "only-co-partner",
                    "protocol": "openid-connect",
                    "protocolMapper": "oidc-audience-mapper",
                    "config": {
                        "included.custom.audience": resource,
                        "access.token.claim": "true",
                        "introspection.token.claim": "true",
                        "id.token.claim": "false",
                    },
                },
            ]
            if resource
            else []
        ),
    }


def public_client(name, redirect):
    return {
        "clientId": name,
        "enabled": True,
        "publicClient": True,
        "protocol": "openid-connect",
        "standardFlowEnabled": True,
        "implicitFlowEnabled": False,
        "directAccessGrantsEnabled": False,
        "serviceAccountsEnabled": False,
        "fullScopeAllowed": False,
        "redirectUris": [redirect],
        "webOrigins": [origin(redirect.rsplit("/oauth/callback", 1)[0])],
        "attributes": {
            "pkce.code.challenge.method": "S256",
            "post.logout.redirect.uris": "+",
            "access.token.lifespan": "300",
        },
        "defaultClientScopes": ["basic"],
        "optionalClientScopes": ["co-partner:mcp"],
    }


def realm(name, site):
    if not re.fullmatch("[a-z0-9][a-z0-9-]{0,39}", name):
        raise ValueError("invalid realm")
    site = origin(site)
    return {
        "realm": name,
        "enabled": True,
        "sslRequired": "all",
        "registrationAllowed": False,
        "resetPasswordAllowed": False,
        "bruteForceProtected": True,
        "revokeRefreshToken": True,
        "refreshTokenMaxReuse": 0,
        "accessTokenLifespan": 300,
        "ssoSessionIdleTimeout": 1800,
        "ssoSessionMaxLifespan": 36000,
        "clientScopes": [scope("co-partner:mcp", site + "/mcp")],
        "clients": [
            public_client("co-partner-workbench", site + "/oauth/callback"),
            {
                "clientId": site + "/mcp",
                "protocol": "openid-connect",
                "publicClient": False,
                "standardFlowEnabled": False,
                "directAccessGrantsEnabled": False,
                "serviceAccountsEnabled": False,
                "fullScopeAllowed": False,
                "defaultClientScopes": [],
                "optionalClientScopes": [],
            },
        ],
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--realm", default="co-partner")
    p.add_argument("--site", required=True)
    args = p.parse_args()
    print(json.dumps(realm(args.realm, args.site), ensure_ascii=False, indent=2))
