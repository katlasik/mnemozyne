import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useTranslation } from "react-i18next";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";

import "./i18n";
import "./styles/app.css";
import { LoginPage } from "./account/LoginPage";
import { ProfilePage } from "./account/ProfilePage";
import { SessionProvider } from "./account/session";
import { QuestionsPage } from "./questions/QuestionsPage";
import { TagsPage } from "./questions/TagsPage";
import { GamePage } from "./game/GamePage";
import { MultiplayerPage } from "./game/MultiplayerPage";
import { RankingPage } from "./ranking/RankingPage";
import { StatsPage } from "./stats/StatsPage";

const PAGE_TITLE_KEYS = {
  game: "game.title",
  questions: "questions.title",
  tags: "tags.title",
  login: "login.title",
  profile: "profile.title",
  stats: "stats.title",
  ranking: "ranking.title",
  multiplayer: "game.multiplayer.title",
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
            path="/multiplayer"
            element={
              <>
                <Title page="multiplayer" />
                <MultiplayerPage />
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
          <Route
            path="/ranking"
            element={
              <>
                <Title page="ranking" />
                <RankingPage />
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
