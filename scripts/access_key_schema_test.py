"""Exercise the v16→v17 cutover on a private SQLite file without production access."""
import pathlib,sqlite3,tempfile,unittest
ROOT=pathlib.Path(__file__).resolve().parents[1]
class Cutover(unittest.TestCase):
 def test_existing_identity_survives_and_every_old_key_is_gone(self):
  with tempfile.TemporaryDirectory() as directory:
   con=sqlite3.connect(pathlib.Path(directory)/'fixture.sqlite')
   con.execute('pragma foreign_keys=on')
   migrations=sorted((ROOT/'migrations/sqlite').glob('*.sql'))
   for path in migrations:
    if path.name.startswith('0017'): break
    con.executescript(path.read_text())
   con.execute("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES('old','example','sub','EXECUTOR','old',1,1)")
   con.execute("INSERT INTO oauth_clients(client_id,actor_id,secret_digest,client_type) VALUES('previous','old','discard','SERVICE')")
   con.executescript((ROOT/'migrations/sqlite/0017_access_keys.sql').read_text())
   self.assertEqual(con.execute("SELECT display_name FROM principals WHERE id='old'").fetchone()[0],'old')
   tables={r[0] for r in con.execute("SELECT name FROM sqlite_schema WHERE type='table'")}
   self.assertFalse(any(t.startswith('oauth_') for t in tables))
   self.assertTrue({'mcp_invitations','mcp_clients','mcp_access_keys','identity_accounts'} <= tables)
   self.assertEqual(con.execute('SELECT count(*) FROM mcp_access_keys').fetchone()[0],0)
   self.assertFalse(con.execute('pragma foreign_key_check').fetchall())
if __name__=='__main__': unittest.main()
