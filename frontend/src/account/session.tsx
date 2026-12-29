// Who is logged in: asked from the server once on load, then updated by login (also after a mailed code) and logout.

import { createContext, useContext, useEffect, useState, type ReactNode } from "react";

import { fetchMe, type User } from "./api";

interface Session {
  /** undefined: not known yet; null: logged out. */
  user: User | null | undefined;
  setUser: (user: User | null) => void;
}

const SessionContext = createContext<Session>({ user: undefined, setUser: () => {} });

export function SessionProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<User | null | undefined>(undefined);

  useEffect(() => {
    const abort = new AbortController();
    fetchMe(abort.signal)
      .then(setUser)
      .catch((e) => {
        if (abort.signal.aborted) return;
        console.error(e);
        setUser(null); // server unreachable: play as a guest
      });
    return () => abort.abort();
  }, []);

  return <SessionContext value={{ user, setUser }}>{children}</SessionContext>;
}

export const useSession = () => useContext(SessionContext);
