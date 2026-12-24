import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useTranslation } from "react-i18next";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";

import "./i18n";
import "./styles/app.css";
import { ConfirmPage } from "./account/ConfirmPage";
import { LoginPage } from "./account/LoginPage";
import { ProfilePage } from "./account/ProfilePage";
import { ResetPasswordPage } from "./account/ResetPasswordPage";
import { SessionProvider } from "./account/session";
import { QuestionsPage } from "./questions/QuestionsPage";
import { TagsPage } from "./questions/TagsPage";
import { GamePage } from "./game/GamePage";
import { StatsPage } from "./stats/StatsPage";

const PAGE_TITLE_KEYS = {
  game: "game.title",
  questions: "questions.title",
  tags: "tags.title",
  login: "login.title",
  confirm: "confirm.title",
  reset: "reset.title",
  profile: "profile.title",
  stats: "stats.title",
} as const;

function Title({ page }: { page: keyof typeof PAGE_TITLE_KEYS }) {
  const { t } = useTranslation();
  const app = t(PAGE_TITLE_KEYS.game);
  const title = page === "game" ? app : t("pageTitle", { page: t(PAGE_TITLE_KEYS[page]), app });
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
            path="/questions"
            element={
              <>
                <Title page="questions" />
                <QuestionsPage />
              </>
            }
          />
          <Route
            path="/questions/tags"
            element={
              <>
                <Title page="tags" />
                <TagsPage />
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
            path="/confirm"
            element={
              <>
                <Title page="confirm" />
                <ConfirmPage />
              </>
            }
          />
          <Route
            path="/reset-password"
            element={
              <>
                <Title page="reset" />
                <ResetPasswordPage />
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
          <Route
            path="/profile/stats"
            element={
              <>
                <Title page="stats" />
                <StatsPage />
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
