import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useTranslation } from "react-i18next";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";

import "./i18n";
import "./styles/app.css";
import { AdminPage } from "./admin/AdminPage";
import { GamePage } from "./game/GamePage";

function Title({ page }: { page?: "admin" }) {
  const { t } = useTranslation();
  const title = page === "admin" ? `Mnemozyne — ${t("admin.title")}` : "Mnemozyne";
  useEffect(() => {
    document.title = title;
  }, [title]);
  return null;
}

function App() {
  return (
    <BrowserRouter>
      <Routes>
        <Route
          path="/"
          element={
            <>
              <Title />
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
        <Route path="*" element={<Navigate to="/" replace />} />
      </Routes>
    </BrowserRouter>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
