import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useTranslation } from "react-i18next";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";

import "./i18n";
import "./styles/app.css";
import { LoginPage } from "./account/LoginPage";
import { ProfilePage } from "./account/ProfilePage";
import { SessionProvider } from "./account/session";
import { AdminPage } from "./admin/AdminPage";
import { GamePage } from "./game/GamePage";

const PAGE_TITLE_KEYS = {
  game: "game.title",
  admin: "admin.title",
  login: "login.title",
  profile: "profile.title",
} as const;

function Title({ page }: { page: keyof typeof PAGE_TITLE_KEYS }) {
  const { t } = useTranslation();
  const title = t(PAGE_TITLE_KEYS[page]);
  useEffect(() => {
    document.title = title;
  }, [title]);
  return null;
}

function App() {
  return (
    <BrowserRouter>
      <SessionProvider>
        <Routes>
          <Route
            path="/"
            element={
              <>
                <Title page="game" />
                <GamePage />
              </>
            }
          />
          <Route
            path="/admin"
            element={
              <>
                <Title page="admin" />
                <AdminPage />
              </>
            }
          />
          <Route
            path="/login"
            element={
              <>
                <Title page="login" />
                <LoginPage />
              </>
            }
          />
          <Route
            path="/profile"
            element={
              <>
                <Title page="profile" />
                <ProfilePage />
              </>
            }
          />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </SessionProvider>
    </BrowserRouter>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
