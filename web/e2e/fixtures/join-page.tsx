import { createRoot } from 'react-dom/client';
import css from '../../app-ui/app.css';
import JoinPage from '../../components/JoinPage';

const style = document.createElement('style');
style.textContent = css as unknown as string;
document.head.append(style);
createRoot(document.getElementById('root')!).render(<JoinPage />);
